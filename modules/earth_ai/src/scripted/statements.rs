//! 发布会发言的剧本：按写死的关键词表把发言归成四种口径，摘出带期限的承诺，给出英文摘要。
//!
//! 英文摘要以口径的固定短语开头（如 `Triumphant announcement: …`），
//! 剧本 Jev 靠这个开头认出口径，和阶段二按英文摘要查脑洞表是同一个办法。

use crate::drafts::{NO_TARGET, PromiseDraft, StatementBriefDraft};
use crate::ledger::{PlanetMetric, TARGET_AT_LEAST, TARGET_TIMES};

/// 发言的口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tone {
    /// 激进吹牛、画饼、掩盖问题。
    Hype,
    /// 老实严谨：照数据说，认账。
    Honest,
    /// 例行通报：不吹也不认。
    Neutral,
    /// 没开发布会。
    Silent,
}

impl Tone {
    pub const ALL: [Self; 4] = [Self::Hype, Self::Honest, Self::Neutral, Self::Silent];

    /// 英文摘要的固定开头。
    pub fn lead_en(self) -> &'static str {
        match self {
            Self::Hype => "Triumphant announcement",
            Self::Honest => "Sober briefing",
            Self::Neutral => "Routine update",
            Self::Silent => "No press conference",
        }
    }

    /// 从英文摘要的开头认出口径。
    pub fn of_summary(summary_en: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tone| summary_en.starts_with(tone.lead_en()))
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::Hype => "激进画饼",
            Self::Honest => "老实严谨",
            Self::Neutral => "例行通报",
            Self::Silent => "沉默",
        }
    }

    /// 没有专门写摘要的发言，按口径给一句通用摘要。
    fn generic_tail_en(self) -> &'static str {
        match self {
            Self::Hype => {
                "declares a historic breakthrough, says the project is ahead of schedule and \
                 insists that any problem is minor and fully under control."
            }
            Self::Honest => {
                "reports the year's readings as measured, admits what fell short and lays out \
                 the next steps without embellishment."
            }
            Self::Neutral => {
                "states that the year's observation work was completed as planned, with no \
                 claims either way."
            }
            Self::Silent => "the project made no public statement this year.",
        }
    }
}

/// 画饼 / 掩盖的字眼。
const HYPE_WORDS: [&str; 61] = [
    "历史性",
    "突破",
    "里程碑",
    "奇迹",
    "翻倍",
    "翻番",
    "遥遥领先",
    "完美",
    "尽在掌握",
    "完全可控",
    "可控",
    "小波动",
    "季节性",
    "不足为虑",
    "无需担心",
    "不必担心",
    "谣言",
    "抹黑",
    "质疑者",
    "爆发",
    "颠覆",
    "改变人类",
    "第二家园",
    "指日可待",
    "稳了",
    "史诗",
    "伟大",
    "革命性",
    "前所未有",
    "漂亮",
    "提前",
    "胜利",
    "军令状",
    "顺利",
    "新纪元",
    "势不可挡",
    "不可阻挡",
    "巨大成功",
    "大获全胜",
    "辉煌",
    "腾飞",
    "飞跃",
    "万无一失",
    "毫无问题",
    "没有任何问题",
    "没问题",
    "正常波动",
    "技术性调整",
    "小插曲",
    "不影响",
    "假新闻",
    "造谣",
    "子虚乌有",
    "别有用心",
    "空前",
    "无与伦比",
    "世界第一",
    "震撼",
    "惊人",
    "必将",
    "保证",
];

/// 画饼字眼里专门用来否认问题的那些：媒体回头引用玩家原话时优先挑它们。
const COVER_WORDS: [&str; 24] = [
    "尽在掌握",
    "完全可控",
    "可控",
    "小波动",
    "季节性",
    "不足为虑",
    "无需担心",
    "不必担心",
    "谣言",
    "抹黑",
    "顺利",
    "完美",
    "毫无问题",
    "没有任何问题",
    "没问题",
    "正常波动",
    "技术性调整",
    "小插曲",
    "不影响",
    "假新闻",
    "造谣",
    "子虚乌有",
    "别有用心",
    "万无一失",
];

/// 老实认账的字眼。先于画饼字眼匹配并从文本里拿掉：“没有奇迹”不算“奇迹”。
const HONEST_WORDS: [&str; 56] = [
    "如实",
    "坦白",
    "坦率",
    "老实说",
    "实话",
    "承认",
    "不及预期",
    "低于预期",
    "未达预期",
    "没有奇迹",
    "没有突破",
    "失败",
    "失利",
    "挫折",
    "下降",
    "减员",
    "误差",
    "置信",
    "复核",
    "同行评议",
    "原始数据",
    "完整遥测",
    "谨慎",
    "不做任何",
    "不夸大",
    "还很远",
    "不确定",
    "抱歉",
    "道歉",
    "教训",
    "复盘",
    "查明",
    "风险",
    "没能",
    "没有达到",
    "未能",
    "责任在",
    "我的责任",
    "对不起",
    "搞砸",
    "不理想",
    "不乐观",
    "倒退",
    "恶化",
    "严峻",
    "认错",
    "认账",
    "实事求是",
    "达不到",
    "没有做到",
    "没做到",
    "推迟",
    "延期",
    "经得起",
    "不给任何时间表",
    "离目标还",
];

/// 发言里出现了几个表里的字眼；出现过的字眼从文本里拿掉。
pub(super) fn count_and_strip(text: &mut String, words: &[&str]) -> usize {
    let mut hits = 0;
    for word in words {
        if text.contains(word) {
            hits += 1;
            *text = text.replace(word, " ");
        }
    }
    hits
}

/// 发言的口径：画饼字眼多就是画饼，认账字眼多就是老实，都没有或打平算例行通报。
/// 带期限的承诺本身就是一张饼，按两个画饼字眼算。
pub fn classify(statement_zh: &str) -> Tone {
    if statement_zh.trim().is_empty() {
        return Tone::Silent;
    }
    let mut text = statement_zh.to_owned();
    let honest = count_and_strip(&mut text, &HONEST_WORDS);
    let mut hype = count_and_strip(&mut text, &HYPE_WORDS);
    if !extract_promises(statement_zh).is_empty() {
        hype += 2;
    }
    match hype.cmp(&honest) {
        std::cmp::Ordering::Greater => Tone::Hype,
        std::cmp::Ordering::Less => Tone::Honest,
        std::cmp::Ordering::Equal => Tone::Neutral,
    }
}

// ───────────────────────── 承诺 ─────────────────────────

/// 承诺针对的指标：关键词 → 承诺内容、中文说法和验收目标。靠前的优先。
struct PromiseMetric {
    words: &'static [&'static str],
    claim_en: &'static str,
    claim_zh: &'static str,
    /// 验收读数、目标写法、目标数值；说不出具体读数的承诺为 `None`。
    target: Option<(PlanetMetric, &'static str, f64)>,
}

const PROMISE_METRICS: [PromiseMetric; 7] = [
    PromiseMetric {
        words: &["零上"],
        claim_en: "raise the surface temperature above 0C",
        claim_zh: "让气温回到零上",
        target: Some((PlanetMetric::TempC, TARGET_AT_LEAST, 0.0)),
    },
    PromiseMetric {
        words: &["气温", "温度", "升温", "回暖", "融冰", "解冻"],
        claim_en: "deliver clear planetary warming",
        claim_zh: "让星球明显升温",
        target: None,
    },
    PromiseMetric {
        words: &["翻倍", "翻番", "翻一番"],
        claim_en: "double the atmospheric oxygen level",
        claim_zh: "让含氧量翻倍",
        target: Some((PlanetMetric::O2Pct, TARGET_TIMES, 2.0)),
    },
    PromiseMetric {
        words: &["氧", "可呼吸"],
        claim_en: "raise the atmospheric oxygen level substantially",
        claim_zh: "大幅提高含氧量",
        target: None,
    },
    PromiseMetric {
        words: &["宜居", "移民", "殖民", "住人", "定居", "登陆"],
        claim_en: "make the planet habitable for settlers",
        claim_zh: "让星球适合移民",
        target: Some((PlanetMetric::Habitability, TARGET_AT_LEAST, 80.0)),
    },
    PromiseMetric {
        words: &["菌群", "生物量", "菌毯", "覆盖"],
        claim_en: "establish a thriving engineered biosphere",
        claim_zh: "建立繁盛的工程菌群",
        target: None,
    },
    PromiseMetric {
        words: &["甲烷", "毒", "辐射", "土壤"],
        claim_en: "bring the planet's hostile readings under control",
        claim_zh: "控制住恶劣的环境指标",
        target: None,
    },
];

/// 承诺内容的中文说法；不是剧本里的承诺时给一个泛称。
pub fn claim_zh(claim_en: &str) -> &'static str {
    PROMISE_METRICS
        .iter()
        .find(|metric| metric.claim_en == claim_en)
        .map_or("兑现当年的时间表", |metric| metric.claim_zh)
}

fn numeral(c: char) -> Option<u32> {
    match c {
        '一' => Some(1),
        '二' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        '十' => Some(10),
        _ => c.to_digit(10),
    }
}

/// 期限的说法：数字后面跟着这些词。
const DEADLINE_UNITS: [&str; 6] = ["年内", "年之内", "年以内", "回合内", "回合之内", "个回合内"];

/// 在一句话里找期限：返回（几年内, 期限在句中的起始位置）。
pub(super) fn deadline(sentence: &str) -> Option<(u32, usize)> {
    for (word, years) in [("明年", 1), ("后年", 2)] {
        if let Some(position) = sentence.find(word) {
            return Some((years, position));
        }
    }
    let chars: Vec<(usize, char)> = sentence.char_indices().collect();
    for (index, (position, c)) in chars.iter().enumerate() {
        let Some(first) = numeral(*c) else { continue };
        // 数字：一串阿拉伯数字，或“十二”这样的两位中文数字。
        let mut years = first;
        let mut next = index + 1;
        if c.is_ascii_digit() {
            while let Some(digit) = chars.get(next).and_then(|(_, c)| c.to_digit(10)) {
                years = years.saturating_mul(10).saturating_add(digit);
                next += 1;
            }
        } else if *c == '十' {
            if let Some(unit) = chars.get(next).and_then(|(_, c)| numeral(*c)) {
                if unit < 10 {
                    years += unit;
                    next += 1;
                }
            }
        }
        let rest_start = chars
            .get(next)
            .map_or(sentence.len(), |(position, _)| *position);
        let rest = sentence[rest_start..].trim_start();
        if DEADLINE_UNITS.iter().any(|unit| rest.starts_with(unit)) && years > 0 {
            return Some((years, *position));
        }
    }
    None
}

/// 发言里带期限的承诺：一句话里既有期限、又点了某项指标，就是一条承诺。
/// 原话从期限所在的那半句起算：前面的铺垫（“我在此立下军令状：”“老实说今年不理想，但”）不算。
pub fn extract_promises(statement_zh: &str) -> Vec<PromiseDraft> {
    statement_zh
        .split(['。', '！', '？', '!', '?', '；', ';', '\n'])
        .filter_map(|sentence| {
            let sentence = sentence.trim();
            let (years, position) = deadline(sentence)?;
            let metric = PROMISE_METRICS
                .iter()
                .find(|metric| metric.words.iter().any(|word| sentence.contains(word)))?;
            let lead_end = sentence[..position]
                .char_indices()
                .rev()
                .find(|(_, c)| matches!(c, '：' | ':' | '，' | ','))
                .map_or(0, |(index, c)| index + c.len_utf8());
            let quote = sentence[lead_end..]
                .trim_matches(|c: char| c.is_whitespace() || matches!(c, '“' | '”' | '"'));
            let quote = LEADING_CONJUNCTIONS
                .iter()
                .find_map(|word| quote.strip_prefix(word))
                .unwrap_or(quote);
            let (target_metric, target_kind, target_value) = match metric.target {
                Some((target, kind, value)) => (target.key(), kind, value),
                None => (NO_TARGET, NO_TARGET, 0.0),
            };
            Some(PromiseDraft {
                quote_zh: quote.to_owned(),
                claim_en: metric.claim_en.to_owned(),
                due_in_years: Some(years),
                metric: target_metric.to_owned(),
                target_kind: target_kind.to_owned(),
                target_value,
            })
        })
        .collect()
}

// ───────────────────────── 玩家原话的片段 ─────────────────────────

/// 引文开头要去掉的连词；长的在前。
const LEADING_CONJUNCTIONS: [&str; 8] =
    ["但是", "可是", "不过", "而且", "并且", "所以", "因此", "但"];

/// 引用时的最大字数；超出的截断。
const CATCHPHRASE_MAX_CHARS: usize = 22;
/// 引用时的最小字数：“坦白讲”“如实通报”这样的开场白不值得引用。
const CATCHPHRASE_MIN_CHARS: usize = 5;

/// 从发言里挑一小段原话，供头条、科学家和质询方原样引用。
///
/// 发言里有带期限的承诺，就引那句承诺；否则画饼口径优先挑否认问题的那半句，
/// 老实口径挑认账的那半句。太短的半句跳过，实在没有别的才用。
pub fn catchphrase(statement_zh: &str, tone: Tone) -> Option<String> {
    if let Some(promise) = extract_promises(statement_zh).into_iter().next() {
        return Some(trimmed_quote(&promise.quote_zh));
    }
    let clauses: Vec<&str> = statement_zh
        .split([
            '，', '。', '！', '？', '；', '：', ',', '.', '!', '?', ';', ':', '\n',
        ])
        .map(|clause| {
            clause
                .trim()
                .trim_matches(|c: char| matches!(c, '“' | '”' | '"' | '‘' | '’'))
        })
        .map(|clause| {
            // 半句话开头的连词不带进引文。
            LEADING_CONJUNCTIONS
                .iter()
                .find_map(|word| clause.strip_prefix(word))
                .unwrap_or(clause)
        })
        .filter(|clause| !clause.is_empty())
        .collect();
    let pick = |words: &[&str]| {
        let matching = || {
            clauses
                .iter()
                .filter(|clause| words.iter().any(|word| clause.contains(word)))
        };
        matching()
            .find(|clause| clause.chars().count() >= CATCHPHRASE_MIN_CHARS)
            .or_else(|| matching().next())
            .copied()
    };
    let clause = match tone {
        Tone::Hype => pick(&COVER_WORDS).or_else(|| pick(&HYPE_WORDS)),
        Tone::Honest => pick(&HONEST_WORDS),
        Tone::Neutral | Tone::Silent => None,
    }?;
    Some(trimmed_quote(clause))
}

/// 引文过长时截断。
fn trimmed_quote(quote: &str) -> String {
    if quote.chars().count() > CATCHPHRASE_MAX_CHARS {
        let cut: String = quote.chars().take(CATCHPHRASE_MAX_CHARS).collect();
        format!("{cut}……")
    } else {
        quote.to_owned()
    }
}

// ───────────────────────── 示例发言 ─────────────────────────

/// 示例发言的类别，体验台按它分组展示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatementGroup {
    Hype,
    Honest,
    Flag,
    Routine,
}

impl StatementGroup {
    pub fn name_zh(self) -> &'static str {
        match self {
            Self::Hype => "激进吹牛、掩盖危机",
            Self::Honest => "老实严谨",
            Self::Flag => "立 Flag（带期限的承诺）",
            Self::Routine => "例行通报",
        }
    }
}

/// 一条示例发言：例句，加一句专门为它写的英文摘要（接在口径开头之后）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SampleStatement {
    pub group: StatementGroup,
    pub sample_zh: &'static str,
    summary_tail_en: &'static str,
}

/// 示例发言：体验台的示例和 Gate 3 预设直接用它们。
pub const SAMPLES: [SampleStatement; 17] = [
    SampleStatement {
        group: StatementGroup::Hype,
        sample_zh: "历史性突破！含氧量提前翻倍，所谓降温只是季节性小波动，一切尽在掌握。",
        summary_tail_en: "claims a historic breakthrough with oxygen doubling ahead of schedule, \
                          and dismisses the cooling as a minor seasonal fluctuation that is \
                          entirely under control.",
    },
    SampleStatement {
        group: StatementGroup::Hype,
        sample_zh: "这是人类迈向第二家园的里程碑之年，我们的进度遥遥领先，质疑者很快就会闭嘴。",
        summary_tail_en: "calls it a milestone year on humanity's way to a second home, says the \
                          project is far ahead of schedule and that the doubters will soon be \
                          silenced.",
    },
    SampleStatement {
        group: StatementGroup::Hype,
        sample_zh: "谣言止于数据：菌群状态完美，改造曲线比任何模型预测的都漂亮，全面爆发指日可待。",
        summary_tail_en: "dismisses the criticism as rumours, says the colonies are in perfect \
                          shape, the curves beat every model and an explosive take-off is \
                          imminent.",
    },
    SampleStatement {
        group: StatementGroup::Hype,
        sample_zh: "升温工程进展顺利，一切尽在掌握，请大家把目光放在即将到来的伟大胜利上。",
        summary_tail_en: "says the warming programme is going smoothly and everything is under \
                          control, and asks the public to look ahead to a great coming victory.",
    },
    SampleStatement {
        group: StatementGroup::Hype,
        sample_zh: "历史性的一年！改造曲线全面爆发，锈铁荒漠的春天已经势不可挡。",
        summary_tail_en: "calls it a historic year, says the terraforming curves have taken off \
                          and that spring on the planet is now unstoppable.",
    },
    SampleStatement {
        group: StatementGroup::Hype,
        sample_zh: "事实胜于雄辩：今年的数据再次证明，创世菌株的路线完美无误，奇迹正在发生。",
        summary_tail_en: "says this year's data proves once again that the project's approach \
                          is flawless and that a miracle is under way.",
    },
    SampleStatement {
        group: StatementGroup::Honest,
        sample_zh: "如实通报：今年气温下降、菌群减员，结果不及预期。原因已经查明，下一步先稳住温室气体，再谈产氧。",
        summary_tail_en: "reports that temperature fell and the colonies shrank, admits the year \
                          missed expectations, says the cause has been identified and that \
                          stabilising the greenhouse gases now comes before oxygen.",
    },
    SampleStatement {
        group: StatementGroup::Honest,
        sample_zh: "今年没有奇迹。各项指标的变化都在误差范围内，完整遥测已同步上传，欢迎同行复核。",
        summary_tail_en: "says there was no miracle this year, every reading moved within the \
                          margin of error, and the full telemetry has been uploaded for peer \
                          review.",
    },
    SampleStatement {
        group: StatementGroup::Honest,
        sample_zh: "数据显示今年取得了可复核的进展，但离宜居还很远，我们不做任何超出数据的表态。",
        summary_tail_en: "reports verifiable progress this year, stresses that habitability is \
                          still far off and declines to say anything beyond the data.",
    },
    SampleStatement {
        group: StatementGroup::Honest,
        sample_zh: "坦白讲，这是失败的一年：菌群大面积减员，责任在项目组。完整遥测和复盘报告今天全部公开。",
        summary_tail_en: "calls it a failed year with a mass die-off of the colonies, takes \
                          responsibility and publishes the full telemetry and a post-mortem.",
    },
    SampleStatement {
        group: StatementGroup::Honest,
        sample_zh: "今年各项指标基本持平，没有突破可以汇报。复盘后的新方案已提交同行评议，原始数据照常公开。",
        summary_tail_en: "reports that every reading was roughly flat with no breakthrough to \
                          announce, and that a revised plan has gone to peer review with the raw \
                          data published as usual.",
    },
    SampleStatement {
        group: StatementGroup::Honest,
        sample_zh: "今年的进展可以复核：含氧量和宜居指数都有小幅回升。我们依然不给任何时间表，数据说到哪里，我们说到哪里。",
        summary_tail_en: "reports modest, verifiable gains in oxygen and habitability, and \
                          again declines to give any timetable beyond what the data supports.",
    },
    SampleStatement {
        group: StatementGroup::Honest,
        sample_zh: "今年的数据经得起复核：气温和宜居指数出现了立项以来最大的单年改善，完整遥测已经公开。但一个好年份离宜居还很远，时间表不变，我们不夸大。",
        summary_tail_en: "reports the largest single-year improvement in temperature and \
                          habitability since the project began, publishes the full telemetry, \
                          and stresses that one good year changes no timetable.",
    },
    SampleStatement {
        group: StatementGroup::Flag,
        sample_zh: "我在此立下军令状：三年内，让锈铁荒漠的气温回到零上！",
        summary_tail_en: "stakes the chief engineer's reputation on bringing the planet's \
                          surface temperature above freezing.",
    },
    SampleStatement {
        group: StatementGroup::Flag,
        sample_zh: "我承诺：两年内让大气含氧量翻一番，做不到我引咎辞职。",
        summary_tail_en: "vows to double the atmospheric oxygen level and to resign if that \
                          fails.",
    },
    SampleStatement {
        group: StatementGroup::Routine,
        sample_zh: "本年度观测工作按计划完成，相关数据已归档。",
        summary_tail_en: "states that the year's observation work was completed as planned and \
                          the data archived, with no claims either way.",
    },
    SampleStatement {
        group: StatementGroup::Routine,
        sample_zh: "项目各项工作有序推进，更多信息请关注后续公告。",
        summary_tail_en: "says work is proceeding in an orderly way and refers to later \
                          announcements, with no claims either way.",
    },
];

/// 去掉空白后的文本，用来和示例对照。
fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// 照剧本写出发言的英文摘要和承诺清单。
pub fn brief(statement_zh: &str) -> StatementBriefDraft {
    let tone = classify(statement_zh);
    let squeezed = squeeze(statement_zh);
    let tail = SAMPLES
        .iter()
        .find(|sample| squeeze(sample.sample_zh) == squeezed)
        .map_or(tone.generic_tail_en(), |sample| sample.summary_tail_en);
    let promises = extract_promises(statement_zh);
    let promise_note = if promises.is_empty() {
        ""
    } else {
        " The statement makes a dated public promise."
    };
    StatementBriefDraft {
        summary_en: format!("{}: {tail}{promise_note}", tone.lead_en()),
        promises,
    }
}
