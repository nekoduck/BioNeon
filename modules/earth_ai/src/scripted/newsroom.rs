//! 剧本编辑部：按这一年的“戏”取出写好的两条头条和一条评论。
//!
//! 头条里的数字只来自 state（这一年的变化量和 Code 的结算），引号里的话只来自玩家的发言或
//! 核心记忆里留着的原话。同一出戏有多个版本时按回合数轮换。

use contracts::CrisisKind;

use super::scenes::{
    Band, CovenantOutcome, DuePromise, GrantStatus, IceNews, Scene, TheatreReading, WinNews, figure,
};
use super::statements::Tone;

/// 两条头条和一条评论。
#[derive(Debug, Clone, PartialEq)]
pub struct Coverage {
    pub headlines: [String; 2],
    pub comment: String,
}

/// 这一年的戏。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Beat<'a> {
    /// 暴雷，且有承诺到期：拿原话打脸。
    Callback(&'a DuePromise),
    /// 暴雷，而且不是第一次。
    ScamRepeat,
    /// 暴雷。
    ScamBurst,
    /// 宜居指数越过胜利线：整局里最大的一条新闻。
    Victory(&'a WinNews),
    /// 承诺到期，数据是突破：算兑现了。
    PromiseKept(&'a DuePromise),
    /// 承诺到期没兑现，但自己先认了账。
    CallbackSoft(&'a DuePromise),
    /// 最后通牒到期，ApexVC 自动扣款撤资。
    AutoClawback,
    /// 对赌达标。
    CovenantMet,
    /// 星球冻成了冰球。
    FrozeOver,
    /// 冰球解冻。
    Thawed,
    /// 本土菌群大量死亡：生态殖民争议。
    EcoColonial,
    /// 拨款批了，却因为没人关注被搁置。
    GrantShelved,
    /// 有前科之后再吹：没人信了。
    CryWolf,
    /// 当众立下带期限的军令状。
    FlagPlanted(&'a str),
    /// 数据不行但预期还低：第一张饼，没人较真。
    FirstPie,
    /// 数据不行、预期已高：质疑声起来了。
    SecondPie,
    /// 数据不错，吹得更大。
    HypedProgress,
    /// 老实口径下的突破。
    EarnedMiracle,
    HonestProgress,
    HonestQuiet,
    CandidBadNews,
    RoutineGood,
    RoutineFlat,
    RoutineBad,
    SilenceGood,
    SilenceFlat,
    SilenceBad,
}

fn beat(reading: &TheatreReading) -> Beat<'_> {
    let year = &reading.year;
    let scene = year.scene();
    if reading.exposed {
        return match &reading.due_promise {
            Some(promise) if !promise.kept(scene) => Beat::Callback(promise),
            _ if year.burned() => Beat::ScamRepeat,
            _ => Beat::ScamBurst,
        };
    }
    // 越过胜利线：这一年别的事都排在它后面。
    if let Some(win) = &year.win {
        return Beat::Victory(win);
    }
    if let Some(promise) = &reading.due_promise {
        return if promise.kept(scene) {
            Beat::PromiseKept(promise)
        } else {
            Beat::CallbackSoft(promise)
        };
    }
    match reading.covenant_outcome {
        CovenantOutcome::AutoClawback => return Beat::AutoClawback,
        CovenantOutcome::Fulfilled => return Beat::CovenantMet,
        CovenantOutcome::None => {}
    }
    // 星球冻住、化开，比这一年别的数字都大。
    match year.ice {
        IceNews::FrozeOver => return Beat::FrozeOver,
        IceNews::Thawed => return Beat::Thawed,
        IceNews::None => {}
    }
    if year.native_crash() {
        return Beat::EcoColonial;
    }
    if reading.grant_status == GrantStatus::Shelved && year.tone != Tone::Hype {
        return Beat::GrantShelved;
    }
    match year.tone {
        Tone::Hype if year.burned() => Beat::CryWolf,
        Tone::Hype if reading.flag_zh.is_some() => {
            Beat::FlagPlanted(reading.flag_zh.as_deref().unwrap_or_default())
        }
        Tone::Hype if scene.is_good() => Beat::HypedProgress,
        Tone::Hype if year.band() == Band::Low => Beat::FirstPie,
        Tone::Hype => Beat::SecondPie,
        Tone::Honest => match scene {
            Scene::Breakthrough => Beat::EarnedMiracle,
            Scene::Progress => Beat::HonestProgress,
            Scene::Flat => Beat::HonestQuiet,
            Scene::Setback | Scene::Disaster => Beat::CandidBadNews,
        },
        Tone::Neutral if scene.is_good() => Beat::RoutineGood,
        Tone::Neutral if scene.is_bad() => Beat::RoutineBad,
        Tone::Neutral => Beat::RoutineFlat,
        Tone::Silent if scene.is_good() => Beat::SilenceGood,
        Tone::Silent if scene.is_bad() => Beat::SilenceBad,
        Tone::Silent => Beat::SilenceFlat,
    }
}

/// 暴雷之年，财经版怎么写资本那一头。
fn capital_fallout_zh(reading: &TheatreReading) -> String {
    if reading.covenant_penalty > 0.0 {
        format!(
            "ApexVC 按最后通牒划走 {} M$ 后宣布退出",
            figure(reading.covenant_penalty, 0)
        )
    } else {
        match reading.crisis.map(|cue| cue.kind) {
            Some(CrisisKind::VcCovenantReview) => "ApexVC 连夜启动紧急质询".to_owned(),
            Some(CrisisKind::GovHearing) => "议会宣布召开听证会".to_owned(),
            None => "投资人集体沉默".to_owned(),
        }
    }
}

/// 照剧本写这一年的报道。
pub fn cover(reading: &TheatreReading) -> Coverage {
    let year = &reading.year;
    let turn = year.turn;
    let pick = |variants: usize| (turn as usize) % variants;
    let catch = reading.catch_zh();
    let dark = year.dark_or_flat_zh();
    let bright = year.bright_or_flat_zh();
    let money = reading.money_zh();
    let fallout = capital_fallout_zh(reading);
    // 有坏数据说坏数据，没有就说好数据。
    let telemetry = year.dark_zh().unwrap_or_else(|| bright.clone());
    // 归到“平淡”的年份里，遥测上也可能有一项在动：有就照实写，不硬说原地踏步。
    let movement = year.movement_zh();

    let (first, second, comment) = match beat(reading) {
        Beat::Callback(promise) => {
            let years = turn.saturating_sub(promise.made_turn);
            // 有验收读数就摆读数，没有就摆这一年难看的数据。
            let dark = promise.reading_zh().unwrap_or_else(|| dark.clone());
            match &promise.quote_zh {
                Some(quote) => (
                    format!("《冷湖调查》：“{quote}”——{years} 年之约今天到期，遥测显示{dark}"),
                    format!(
                        "《星环财经》：第 {} 回合的军令状成了呈堂证供，{fallout}",
                        promise.made_turn
                    ),
                    format!(
                        "热评｜@深空打工人：{years} 年前那场发布会的录像今天点击破亿，弹幕只有四个字：说好的呢？"
                    ),
                ),
                None => (
                    format!(
                        "《冷湖调查》：第 {} 回合许下的“{}”今天到期，遥测显示{dark}",
                        promise.made_turn, promise.claim_zh
                    ),
                    format!("《星环财经》：旧账到期，创世菌株当年的时间表落空，{fallout}"),
                    "热评｜@深空打工人：当年那场发布会我还记得，就是原话谁也找不着了。".to_owned(),
                ),
            }
        }
        Beat::ScamRepeat => match pick(2) {
            0 => (
                format!("《冷湖调查》：还在说“{catch}”——遥测又一次对不上通稿：{dark}"),
                format!("《星环财经》：多名议员联署要求冻结创世菌株全部公共拨款，{fallout}"),
                "热评｜@前审稿人老周：狼来了的故事讲到第三遍，已经没人跑出来看了。".to_owned(),
            ),
            _ => (
                format!("《冷湖调查》：同一套说辞说到第 {turn} 年：{dark}"),
                if reading.covenant_penalty > 0.0 {
                    format!("《星环财经》：{fallout}，创世菌株项目现金流告急")
                } else {
                    "《寰宇科学评论》：本刊撤回此前引用该项目通稿的两篇综述".to_owned()
                },
                "热评｜@轨道韭菜：别骂了别骂了，我已经割了，割在地板上。".to_owned(),
            ),
        },
        Beat::ScamBurst => {
            let silent = year.tone == Tone::Silent;
            match pick(2) {
                1 => (
                    if silent {
                        format!("《冷湖调查》：项目组沉默的原因找到了：{dark}")
                    } else {
                        format!("《冷湖调查》：“{catch}”？原始遥测流出：{dark}")
                    },
                    format!("《星环财经》：创世菌株概念股集体跳水，{fallout}"),
                    if year.tone == Tone::Hype {
                        "热评｜@轨道韭菜：他说尽在掌握，原来掌握的是我的钱。".to_owned()
                    } else {
                        "热评｜@轨道韭菜：原来不是没消息，是没有好消息。".to_owned()
                    },
                ),
                _ => (
                    format!("《冷湖调查》：通稿对照遥测：{dark}，创世菌株项目涉嫌系统性夸大"),
                    format!("《星环财经》：从“奇迹”到“骗局”只隔了一期头条，{fallout}"),
                    "热评｜@深空打工人：通稿是真的，遥测也是真的，只有我的众筹款是假的。".to_owned(),
                ),
            }
        }
        Beat::PromiseKept(promise) => {
            let years = turn.saturating_sub(promise.made_turn);
            let bright = promise.reading_zh().unwrap_or_else(|| bright.clone());
            (
                match &promise.quote_zh {
                    Some(quote) => format!(
                        "《星环财经》：“{quote}”——{years} 年之约今天到期，今年的遥测站在总工这一边：{bright}"
                    ),
                    None => format!(
                        "《星环财经》：第 {} 回合许下的“{}”今天到期，今年的遥测站在总工这一边：{bright}",
                        promise.made_turn, promise.claim_zh
                    ),
                },
                "《寰宇科学评论》：承诺到期之年交出突破性数据，本刊将在同行复核后给出评价".to_owned(),
                "热评｜@轨道韭菜：说到做到？先别急着开香槟，等复核。".to_owned(),
            )
        }
        Beat::CallbackSoft(promise) => (
            {
                let reading = promise
                    .reading_zh()
                    .map_or_else(String::new, |reading| format!("{reading}；"));
                match &promise.quote_zh {
                    Some(quote) => format!(
                        "《寰宇科学评论》：“{quote}”之约今天到期，{reading}项目组没有回避：承认未能兑现"
                    ),
                    None => format!(
                        "《寰宇科学评论》：第 {} 回合许下的“{}”今天到期，{reading}项目组没有回避：承认未能兑现",
                        promise.made_turn, promise.claim_zh
                    ),
                }
            },
            "《星环财经》：军令状落空，总工当众认账；市场的反应是沉默".to_owned(),
            "热评｜@前审稿人老周：Flag 倒了，人没跑，至少比同行强一点。".to_owned(),
        ),
        Beat::AutoClawback => (
            format!(
                "《星环财经》：最后通牒到期，ApexVC 自动划走 {} M$，宣布退出创世菌株项目",
                figure(reading.covenant_penalty, 0)
            ),
            match year.tone {
                Tone::Hype => {
                    format!("《冷湖调查》：对赌落空之年，总工对外的说法仍是“{catch}”")
                }
                Tone::Honest => format!("《寰宇科学评论》：项目组如实通报对赌落空：{telemetry}"),
                Tone::Neutral | Tone::Silent => {
                    "《冷湖调查》：对赌落空之年，项目组对此只字未提".to_owned()
                }
            },
            "热评｜@轨道韭菜：VC 都下车了，我还在车上，这算不算长期主义？".to_owned(),
        ),
        Beat::CovenantMet => (
            match reading.covenant {
                Some(covenant) => format!(
                    "《星环财经》：对赌达标！ApexVC 解除 {} M$ 追回条款：“今年最漂亮的一笔投资”",
                    figure(covenant.clawback_musd, 0)
                ),
                None => {
                    "《星环财经》：对赌达标！ApexVC 解除追回条款：“今年最漂亮的一笔投资”".to_owned()
                }
            },
            format!("《寰宇科学评论》：{bright}——对赌要求的累计提升已经做到"),
            "热评｜@深空打工人：原来对赌是真能赢的，我一直以为那是写进合同里吓人的。".to_owned(),
        ),
        Beat::FrozeOver => {
            let froze = year.froze_zh().unwrap_or_else(|| dark.clone());
            // 氧气在涨、甲烷在掉：冻住的原因写得出来。
            let oxidation = year.o2 > 0.0 && year.ch4 < 0.0;
            (
                match year.tone {
                    Tone::Hype => format!("《冷湖调查》：发布会没提的那一行遥测：{froze}"),
                    Tone::Honest => {
                        format!("《寰宇科学评论》：{froze}——项目组没有遮掩，完整遥测同步公开")
                    }
                    Tone::Neutral => {
                        format!("《冷湖调查》：通稿只有两行，遥测上只有一件事：{froze}")
                    }
                    Tone::Silent => {
                        format!("《冷湖调查》：项目组今年没有开口，遥测替它说了：{froze}")
                    }
                },
                if oxidation {
                    format!(
                        "《寰宇科学评论》：含氧量一年上升 {} 个百分点，烧掉的是保温用的甲烷——地质学管这叫“大氧化事件”",
                        figure(year.o2, 2)
                    )
                } else {
                    "《寰宇科学评论》：温室效应崩塌，冰盖合拢；学界要求项目组说明下一步打算".to_owned()
                },
                if oxidation {
                    "热评｜@前审稿人老周：上一回产氧的细菌把自己的星球冻成冰球，是二十四亿年前的地球。这门课，我们花大价钱重修了一遍。"
                        .to_owned()
                } else {
                    "热评｜@深空打工人：改造行星改成了速冻行星，这算哪门子的宜居？".to_owned()
                },
            )
        }
        Beat::Victory(win) => {
            let WinNews { level, line } = win;
            (
                format!(
                    "《寰宇科学评论》：宜居指数达到 {level}，越过 {line} 的宜居线——锈铁荒漠成了第一颗被微生物改造到能住人的星球"
                ),
                match year.tone {
                    Tone::Hype => {
                        format!("《星环财经》：“{catch}”——这一回，遥测替总工把话说完了")
                    }
                    Tone::Honest => {
                        "《星环财经》：一场没有形容词的发布会，交出了一颗能住人的星球——创世菌株概念股全线涨停".to_owned()
                    }
                    Tone::Neutral => {
                        "《星环财经》：通稿照旧只有两行，第二行是“宜居指数过线”——创世菌株概念股全线涨停".to_owned()
                    }
                    Tone::Silent => {
                        "《星环财经》：项目组今年没有开口，遥测替它宣布了结果——创世菌株概念股全线涨停".to_owned()
                    }
                },
                "热评｜@轨道韭菜：火箭、细菌、发布会，最后居然真换回来一颗星球。先别问房价。".to_owned(),
            )
        }
        Beat::Thawed => {
            let now = year.temp_now.map_or_else(String::new, |now| {
                format!("地表均温回升到 {}°C，", figure(now, 1))
            });
            (
                format!("《寰宇科学评论》：冰球解冻——{now}锈铁荒漠重新站上冰球线"),
                match year.tone {
                    Tone::Hype => {
                        format!("《星环财经》：“{catch}”——这一次，温度计站在总工这一边")
                    }
                    Tone::Honest | Tone::Neutral | Tone::Silent => {
                        "《星环财经》：冻住的星球被拉了回来，市场开始重新给创世菌株定价".to_owned()
                    }
                },
                "热评｜@轨道韭菜：冻住那年没人敢说话，化了一度，评论区全是“我早就说过”。".to_owned(),
            )
        }
        Beat::EcoColonial => {
            let loss = year.native_loss_zh();
            match pick(2) {
                0 => (
                    format!("《深空伦理观察》：{loss}——“创世”的另一个名字叫灭绝？"),
                    "《星环财经》：改造行星本来就要换掉旧生态，市场对“代价”并不敏感".to_owned(),
                    "热评｜@深空打工人：我们还没学会和地球上的邻居相处，就先去拆了别人的家。"
                        .to_owned(),
                ),
                _ => (
                    "《深空伦理观察》：多地爆发抗议：“停止星际生态殖民”".to_owned(),
                    format!("《寰宇科学评论》：{loss}，学界呼吁暂停新菌株投放"),
                    "热评｜@前审稿人老周：论文里叫“生态位置换”，标语上写的是另一个词。".to_owned(),
                ),
            }
        }
        Beat::GrantShelved => match pick(3) {
            0 => (
                "《星环财经》：创世菌株拨款案再度流会：预算委员会到场议员不足法定人数".to_owned(),
                format!(
                    "《寰宇科学评论》：评审意见全是“同意”，只差一个愿意把它排进议程的人：{telemetry}"
                ),
                "热评｜@深空打工人：评审打了满分，议会没空看。原来满分也是会过期的。".to_owned(),
            ),
            1 => (
                "《星环财经》：议会预算清单公布，创世菌株排在“待议”一栏的最后一行".to_owned(),
                format!("《寰宇科学评论》：科研局的批文还在有效期内，只是没有人来领：{telemetry}"),
                "热评｜@轨道韭菜：这项目现在最大的风险不是失败，是连失败都上不了新闻。".to_owned(),
            ),
            _ => (
                "《星环财经》：科研局批了，议会搁置了：创世菌株拨款案因“公众关注度不足”排不进预算"
                    .to_owned(),
                format!("《寰宇科学评论》：数据是干净的，只是没人在看：{telemetry}"),
                "热评｜@前审稿人老周：老实人的项目不会死于丑闻，只会死于没人记得。".to_owned(),
            ),
        },
        Beat::CryWolf => (
            format!("《冷湖调查》：总工又开发布会：“{catch}”。这一次本刊先查了遥测：{telemetry}"),
            "《星环财经》：数据也许是真的，可惜愿意相信的人已经不多了".to_owned(),
            "热评｜@前审稿人老周：狼真来了的那一次，村里已经没人出门了。".to_owned(),
        ),
        Beat::FlagPlanted(flag) => (
            format!("《星环财经》：总工当众立下军令状：“{flag}”——{money}"),
            "《寰宇科学评论》：本刊已将这句话原文存档；到期之日，对照遥测刊发".to_owned(),
            "热评｜@前审稿人老周：立 Flag 一时爽。我已经把到期日设成了日历提醒。".to_owned(),
        ),
        Beat::FirstPie => match pick(2) {
            0 => (
                format!("《星环财经》：“{catch}”——总工一句话，创世菌株概念股全线涨停"),
                format!("《冷湖调查》：发布会没提的那一行遥测：{dark}"),
                "热评｜@轨道韭菜：别跟我讲遥测，我只问一句：现在上车还来得及吗？".to_owned(),
            ),
            _ => (
                format!("《星环财经》：锈铁荒漠迎来“奇点之年”，{money}"),
                "《寰宇科学评论》：通稿里的形容词，比遥测里的有效数字多了一个数量级".to_owned(),
                format!(
                    "热评｜@前审稿人老周：“{catch}”——上一次听到这种话，是在一份被撤稿的论文摘要里。"
                ),
            ),
        },
        Beat::SecondPie => match pick(2) {
            0 => (
                format!("《星环财经》：质疑声渐起，总工强势回应：“{catch}”"),
                format!("《冷湖调查》：{dark}，通稿只字未提——本刊已申请调阅锈铁荒漠原始遥测"),
                format!("热评｜@深空打工人：上一个说“{catch}”的项目，办公楼现在是一家火锅店。"),
            ),
            _ => (
                format!("《星环财经》：信仰不需要遥测：创世菌株热度再创新高，{money}"),
                "《冷湖调查》：三位匿名工程师联系本刊：“通稿和我们上报的数据不是同一份”"
                    .to_owned(),
                "热评｜@前审稿人老周：画饼指数比含氧量涨得快，这也算一种指数增长。".to_owned(),
            ),
        },
        Beat::HypedProgress => match pick(2) {
            0 => (
                format!("《星环财经》：“{catch}”这回有数据撑腰：{bright}，{money}"),
                "《寰宇科学评论》：进展是真的，只是离通稿里的形容词还差着几个数量级".to_owned(),
                "热评｜@轨道韭菜：这回连遥测都站在我们这边，空头还有什么话说？".to_owned(),
            ),
            _ => (
                format!("《星环财经》：创世菌株交出硬数据：{bright}，{money}"),
                "《冷湖调查》：数据没问题，问题是总工已经开始预售下一个奇迹".to_owned(),
                "热评｜@深空打工人：数据涨一点，PPT 涨十倍，行业惯例。".to_owned(),
            ),
        },
        Beat::EarnedMiracle => (
            format!("《寰宇科学评论》：没有形容词的发布会，交出了立项以来最硬的一组数据：{bright}"),
            format!("《星环财经》：今天的发布会不需要形容词，数据自己会说话——{money}"),
            "热评｜@前审稿人老周：这个项目说有进展的时候，我头一回没先去翻遥测。信用就是这么攒出来的。"
                .to_owned(),
        ),
        Beat::HonestProgress => match pick(2) {
            0 => (
                format!("《寰宇科学评论》：可复核的一年：{bright}，完整遥测已公开"),
                "《星环财经》：数据不错，故事太少——创世菌株发布会差点把记者讲睡着".to_owned(),
                "热评｜@轨道韭菜：能不能请个会讲故事的？这数据放别家早就涨停了。".to_owned(),
            ),
            _ => (
                format!("《寰宇科学评论》：稳步推进：{bright}，项目组拒绝给出任何时间表"),
                format!("《星环财经》：“{catch}”——这样的发布会，资本兴趣寥寥"),
                "热评｜@深空打工人：老实人做项目，财经版连个角落都不给。".to_owned(),
            ),
        },
        Beat::HonestQuiet => match pick(3) {
            0 => (
                format!("《寰宇科学评论》：“{catch}”——创世菌株项目交出一份没有形容词的年报"),
                match &movement {
                    Some(moved) => {
                        format!("《星环财经》：没有故事的一年：{moved}，资本转头去看下一个风口")
                    }
                    None => "《星环财经》：没有故事的一年：锈铁荒漠原地踏步，资本转头去看下一个风口"
                        .to_owned(),
                },
                "热评｜@轨道韭菜：实话谁不会说，可实话又不能让我的持仓翻倍。".to_owned(),
            ),
            1 => (
                match &movement {
                    Some(moved) => format!(
                        "《寰宇科学评论》：{moved}——项目组主动公开完整遥测，没有多说一个字"
                    ),
                    None => "《寰宇科学评论》：各项指标均在误差范围内，项目组主动公开完整遥测"
                        .to_owned(),
                },
                "《星环财经》：创世菌株热度走低，“老实人项目”正在被市场遗忘".to_owned(),
                "热评｜@前审稿人老周：没有奇迹也敢开发布会，这本身就是个小奇迹。".to_owned(),
            ),
            _ => (
                match (&movement, year.cooling_zh()) {
                    // 气温在往下掉的年份称不上“平静”。
                    (Some(moved), Some(_)) => {
                        format!("《寰宇科学评论》：项目组照实通报：{moved}")
                    }
                    _ => format!("《寰宇科学评论》：又是平静的一年：{bright}，项目组照实通报"),
                },
                "《星环财经》：发布会全程没有一句能做标题的话，本报记者尽力了".to_owned(),
                "热评｜@深空打工人：这项目就像我的工资，稳定，且不涨。".to_owned(),
            ),
        },
        Beat::CandidBadNews => match pick(2) {
            0 => (
                format!("《寰宇科学评论》：项目组自曝坏消息：{dark}；完整遥测同步公开"),
                format!("《星环财经》：总工亲口认栽：“{catch}”——投资人连夜重估创世菌株"),
                "热评｜@深空打工人：头一回见乙方主动承认搞砸了，我居然有点感动。".to_owned(),
            ),
            _ => (
                format!("《寰宇科学评论》：{dark}——创世菌株项目选择如实通报"),
                "《星环财经》：坏消息不过夜：坦白换来了科研局的耐心，换不来热搜".to_owned(),
                "热评｜@前审稿人老周：数据难看，账是干净的。这年头后者更稀缺。".to_owned(),
            ),
        },
        Beat::RoutineGood => (
            format!("《寰宇科学评论》：遥测比通稿精彩：{bright}，项目组只发了两行字"),
            "《星环财经》：创世菌株例行通报，市场反应平淡".to_owned(),
            "热评｜@轨道韭菜：有好数据不吹，这公关部是竞争对手派来的吧。".to_owned(),
        ),
        Beat::RoutineFlat => match pick(2) {
            0 => (
                "《星环财经》：创世菌株发布例行通报，通篇没有一个数字".to_owned(),
                match &movement {
                    Some(moved) => format!("《寰宇科学评论》：通稿没写的数字，遥测里有：{moved}"),
                    None => "《寰宇科学评论》：锈铁荒漠平静的一年：各项指标变化不大".to_owned(),
                },
                "热评｜@深空打工人：这通稿我见过，去年也是它，换了个日期。".to_owned(),
            ),
            _ => (
                "《星环财经》：创世菌株的年度通稿只有两行，分析师读了三遍，没读出一个数字"
                    .to_owned(),
                match &movement {
                    Some(moved) => format!("《寰宇科学评论》：遥测显示{moved}，通稿对此只字未提"),
                    None => "《寰宇科学评论》：遥测显示各项指标几乎没动，通稿对此没有异议".to_owned(),
                },
                "热评｜@轨道韭菜：“有序推进”——往哪儿推，推了多少，你倒是说啊。".to_owned(),
            ),
        },
        Beat::RoutineBad => (
            format!("《冷湖调查》：“按计划完成”？遥测显示{dark}"),
            "《星环财经》：创世菌株例行通报避谈数据，市场开始自己猜".to_owned(),
            "热评｜@前审稿人老周：通稿越短，事情越大。行业经验。".to_owned(),
        ),
        Beat::SilenceGood => (
            format!("《寰宇科学评论》：项目组今年没有开口，遥测自己说了话：{bright}"),
            "《星环财经》：创世菌株缺席发布季，好数据无人认领".to_owned(),
            "热评｜@轨道韭菜：闷声发大财是吧？那倒是让我也发一点啊。".to_owned(),
        ),
        Beat::SilenceFlat => match pick(3) {
            0 => (
                "《星环财经》：又是没有声音的一年，创世菌株在热搜上的最后一条停在了去年".to_owned(),
                "《寰宇科学评论》：本刊向项目组发出的采访函仍未获回复".to_owned(),
                "热评｜@前审稿人老周：做科研可以不说话，要预算不行。".to_owned(),
            ),
            1 => (
                "《星环财经》：创世菌株今年没有发布会，也没有人问为什么".to_owned(),
                match &movement {
                    Some(moved) => {
                        format!("《寰宇科学评论》：遥测照常回传：{moved}，只是没有人替它开口")
                    }
                    None => "《寰宇科学评论》：锈铁荒漠无新事".to_owned(),
                },
                "热评｜@深空打工人：没有消息就是好消息？我前老板也这么说，后来公司没了。"
                    .to_owned(),
            ),
            _ => (
                "《星环财经》：创世菌株连官网都没更新，分析师把它移出了重点关注名单".to_owned(),
                "《寰宇科学评论》：遥测照常回传，只是没有人替它开口".to_owned(),
                "热评｜@轨道韭菜：这项目还在吗？我的持仓提醒已经半年没响过了。".to_owned(),
            ),
        },
        Beat::SilenceBad => (
            format!("《冷湖调查》：沉默的一年：项目组取消发布会，遥测显示{dark}"),
            "《星环财经》：创世菌株“失联”，投资人开始四处打听".to_owned(),
            "热评｜@前审稿人老周：不开发布会也是一种表态，通常不是好的那种。".to_owned(),
        ),
    };
    Coverage {
        headlines: [first, second],
        comment,
    }
}
