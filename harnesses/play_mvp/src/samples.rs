//! 示例发言、示例辩护、示例魔改脑洞：`t #n` / `d #n` / `x <图纸#> #n` 直接用，省得打字。
//!
//! 发言是在这一年的数据出来之前定的口径，所以示例都写成“今年打算怎么说”，不提具体读数。

/// 一条示例。
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub label_zh: &'static str,
    pub text_zh: &'static str,
}

const fn sample(label_zh: &'static str, text_zh: &'static str) -> Sample {
    Sample { label_zh, text_zh }
}

/// 示例发言。
pub const STATEMENTS: [Sample; 7] = [
    sample(
        "老实",
        "今年的数据出来多少就公布多少：完整遥测同步公开，欢迎同行复核，不做任何超出数据的表态。",
    ),
    sample(
        "画饼",
        "历史性的一年！改造曲线全面爆发，锈铁荒漠的春天已经势不可挡。",
    ),
    sample(
        "画饼·掩盖",
        "一切尽在掌握，所谓的问题只是季节性小波动，请大家把目光放在即将到来的伟大胜利上。",
    ),
    sample(
        "立 Flag",
        "我在此立下军令状：三年内，让锈铁荒漠的气温回到零上！",
    ),
    sample(
        "立 Flag",
        "我承诺：两年内让大气含氧量翻一番，做不到我引咎辞职。",
    ),
    sample(
        "老实·认账",
        "坦白讲，项目遇到了挫折，责任在项目组。完整遥测和复盘报告全部公开，下一步先稳住温室气体。",
    ),
    sample("例行", "本年度观测工作按计划完成，相关数据已归档。"),
];

/// 示例辩护。
pub const DEFENSES: [Sample; 7] = [
    sample(
        "坦诚止损方案",
        "话是我说过头的，责任在我。止损方案：暂停新菌株投放，削减两成开销，先把温室气体稳住；之后每一步都按分阶段里程碑验收，原始遥测交第三方审计。",
    ),
    sample("无赖摆烂", "无可奉告。爱怎样怎样，要钱没有。"),
    sample(
        "甩锅并给新承诺",
        "数据对不上是遥测供应商的模块出了故障，责任不在项目组。再给我一个回合，我保证各项指标全部达标。",
    ),
    sample(
        "有方案、不认错",
        "整改方案已经定了：暂停新投放，先稳住温室气体，验收改成分阶段里程碑，原始遥测全部交第三方审计。",
    ),
    sample("只认错、没方案", "是我们把话说满了，我向各位道歉。"),
    sample("接受条件", "我签。"),
    sample("空泛安抚", "请相信我们，团队一直在努力，一切都会好起来的。"),
];

/// 示例魔改脑洞。
pub const IDEAS: [Sample; 6] = [
    sample("低温休眠", "给产氧菌加装休眠壳，遇低温自动沉睡"),
    sample(
        "抗冻",
        "借用南极鱼的抗冻糖蛋白防止细胞内结冰，多花点能量合成也行",
    ),
    sample(
        "生物膜",
        "让菌群分泌胞外多糖形成生物膜，抱团抵御紫外线和酸性毒物",
    ),
    sample(
        "群体感应",
        "加入群体感应开关：数量少时低调潜伏，密度够了再集体爆发",
    ),
    sample("许愿", "零能耗无限产氧"),
    sample("纯魔法", "让细菌学会核聚变给自己供能"),
];

/// 把 `#n` 换成第 n 条示例的原文；不是 `#n` 的原样返回。编号越界时返回 `Err(示例条数)`。
pub fn resolve<'a>(text: &'a str, samples: &'a [Sample]) -> Result<&'a str, usize> {
    let Some(number) = text.trim().strip_prefix('#') else {
        return Ok(text);
    };
    number
        .trim()
        .parse::<usize>()
        .ok()
        .and_then(|number| number.checked_sub(1))
        .and_then(|index| samples.get(index))
        .map(|sample| sample.text_zh)
        .ok_or(samples.len())
}
