//! 剧本里的质询方：ApexVC 合伙人 Kessler 和听证会主席 Okafor。
//!
//! 开场白摆筹码和最要命的事实；回复照 Code 已经做出的裁定说话，金额、回合数原样照抄 state。

use contracts::CrisisKind;

use super::defenses::{self, DefenseStyle};
use super::scenes::{CrisisCue, TheatreReading, figure};
use super::statements::Tone;
use crate::ledger::{self, CapitalCondition};
use crate::ports::{AiError, AiState};
use crate::prompts::keys;
use crate::settlement::CrisisTrigger;

const KESSLER: &str = "ApexVC 合伙人 Kessler";
const OKAFOR: &str = "听证会主席 Okafor";

// ───────────────────────── 开场白 ─────────────────────────

/// 质询方手里最要命的一条：到期的承诺、发布会上的原话，或者通稿和遥测的差距。
fn evidence_zh(reading: &TheatreReading, lead: &str) -> String {
    let year = &reading.year;
    let dark = year.dark_or_flat_zh();
    if let Some(promise) = &reading.due_promise {
        let said = promise.quote_zh.as_deref().unwrap_or(promise.claim_zh);
        // 有验收读数就摆读数。
        let telemetry = match promise.reading_zh() {
            Some(reading) => format!(
                "{}{reading}",
                lead.strip_suffix("上是")
                    .map_or_else(|| lead.to_owned(), |head| format!("{head}显示"),)
            ),
            None => format!("{lead}{dark}"),
        };
        return format!(
            "第 {} 回合，你对着镜头说‘{said}’；今天到期，{telemetry}。",
            promise.made_turn
        );
    }
    match year.tone {
        Tone::Hype => format!("你在发布会上说‘{}’，{lead}{dark}。", reading.catch_zh()),
        Tone::Silent => format!("你们一整年没有发布任何消息，{lead}{dark}。"),
        Tone::Honest | Tone::Neutral => format!("你们的通稿对不上遥测：{lead}{dark}。"),
    }
}

/// 照剧本写质询方的开场白。
pub fn opening(reading: &TheatreReading, cue: CrisisCue) -> String {
    let year = &reading.year;
    let stake = figure(cue.stake_musd, 0);
    match cue.kind {
        CrisisKind::GovHearing => format!(
            "{OKAFOR}：“本委员会今天只讨论一件事：纳税人的钱，有没有被一份通稿骗走。{}\
             今年 {stake} M$ 的续拨款已经冻结。总工程师，请解释。”",
            evidence_zh(reading, "而本委员会拿到的遥测显示")
        ),
        CrisisKind::VcCovenantReview => match reading.covenant {
            Some(covenant) if cue.trigger == CrisisTrigger::CovenantDue => format!(
                "{KESSLER}：“对赌今天到期。条款写的是宜居指数累计 {}，你交出来的是 {}。{}\
                 按合同，我现在就可以划走 {stake} M$。给我一个不这么做的理由。”",
                ledger::signed(covenant.target),
                ledger::signed(covenant.progress),
                if reading.exposed || reading.due_promise.is_some() || year.tone == Tone::Hype {
                    evidence_zh(reading, "遥测上是")
                } else {
                    String::new()
                },
            ),
            Some(covenant) if reading.exposed => format!(
                "{KESSLER}：“我是在新闻推送里看到自己投的项目暴雷的。{}\
                 对赌要的是宜居指数累计 {}，现在是 {}，离验收还有 {} 回合。\
                 {stake} M$ 的追回条款就在我手边——说服我不要现在就启动它。”",
                evidence_zh(reading, "遥测上是"),
                ledger::signed(covenant.target),
                ledger::signed(covenant.progress),
                covenant.due_turn.saturating_sub(year.turn),
            ),
            Some(covenant) => format!(
                "{KESSLER}：“今年的遥测我看了。对赌要的是宜居指数累计 {}，现在是 {}，离验收只剩 {} 回合。{}\
                 {stake} M$ 的追回条款我随时可以启动——说服我再等等。”",
                ledger::signed(covenant.target),
                ledger::signed(covenant.progress),
                covenant.due_turn.saturating_sub(year.turn),
                match year.tone {
                    Tone::Honest => "你的坦诚我欣赏，但我的 LP 不为坦诚付管理费。".to_owned(),
                    Tone::Hype => String::new(),
                    Tone::Neutral | Tone::Silent => format!(
                        "{}——这些，我是自己从遥测里翻出来的。",
                        year.dark_or_flat_zh()
                    ),
                },
            ),
            None => format!(
                "{KESSLER}：“今年的数据我看过了，我的投委会也看过了。{}\
                 我们之间有一份对赌，{stake} M$ 悬在上面。说吧，凭什么让我继续等？”",
                if reading.exposed || year.tone == Tone::Hype {
                    evidence_zh(reading, "遥测上是")
                } else {
                    String::new()
                },
            ),
        },
    }
}

// ───────────────────────── 回复 ─────────────────────────

fn need<'a>(state: &'a AiState, key: &str) -> Result<&'a str, AiError> {
    state
        .get(key)
        .ok_or_else(|| AiError::Unavailable(format!("硬编码剧本读不到 state 里的 {key}")))
}

fn amount(state: &AiState, key: &str) -> String {
    figure(state.number(key).unwrap_or(0.0), 0)
}

/// 资本附加条件，写成 Kessler 嘴里的一句话。
fn condition_zh(condition: Option<CapitalCondition>, new_burn: &str) -> String {
    match condition {
        Some(CapitalCondition::Layoffs) => {
            format!("你自己提的削减我当真了：裁员，固定开销压到每回合 {new_burn} M$。")
        }
        Some(CapitalCondition::CommercialStrain) => {
            "条件只有一个：下一次投放，带上我们参股公司的商业菌株。".to_owned()
        }
        Some(CapitalCondition::CompressTimeline) => "多一个回合都没有。".to_owned(),
        None => String::new(),
    }
}

/// 照剧本写质询方的回复。裁定已经由 Code 做好，锁在 state 里。
pub fn reply(state: &AiState) -> Result<String, AiError> {
    let is_vc = need(state, keys::CRISIS_KIND)? == "vc_covenant_review";
    let concluded = need(state, keys::HEARING_CONCLUDED)? == keys::YES;
    let style =
        DefenseStyle::of_summary(need(state, keys::PLAYER_DEFENSE)?).unwrap_or(DefenseStyle::Vague);
    let defense = defenses::read(state.get(keys::PLAYER_DEFENSE_ZH).unwrap_or_default());
    let blame = defense.blame_zh();
    let stake = amount(state, keys::CRISIS_STAKE_MUSD);

    Ok(if is_vc {
        if concluded {
            vc_ruling(state, style)
        } else {
            match style {
                DefenseStyle::Blame => format!(
                    "{KESSLER}：“{blame}的事，我的法务会去核实——但那是你和{blame}之间的账，不是你和我之间的。\
                     我问的是 {stake} M$。最后一次机会：你自己打算拿什么来换时间？”"
                ),
                DefenseStyle::BlameAndPromise => format!(
                    "{KESSLER}：“{blame}的事，我的法务会去核实。至于新承诺——上一个承诺就是这么把我们带到今天的。\
                     这样吧：把你刚才那句话原样写进条款——下一回合验收，到期不达标，剩下的钱自动划走，不再开会。\
                     签，还是不签？”"
                ),
                DefenseStyle::Admission => format!(
                    "{KESSLER}：“肯认账，这比我见过的大多数创始人强。但认错不是方案。\
                     最后问一次：接下来具体停什么、砍什么、哪一回合给我看结果？”"
                ),
                DefenseStyle::Accept => format!(
                    "{KESSLER}：“同意什么？我还没开价。那我现在开：下一回合验收，到期不达标，钱自动划走，不再开会。\
                     你要是真同意，就再说一遍，让书记员记下来。”"
                ),
                _ => format!(
                    "{KESSLER}：“‘请相信我们’不是一个数字。我的投委会明天开会，我得带一句能写进纪要的话进去。\
                     最后问一次：具体停什么、砍什么、哪一回合验收？”"
                ),
            }
        }
    } else if concluded {
        gov_ruling(state, style)
    } else {
        match style {
            DefenseStyle::Blame | DefenseStyle::BlameAndPromise => format!(
                "{OKAFOR}：“本委员会不负责裁决你和{blame}之间的纠纷。记录在案的事实是：通稿由你签发。\
                 最后一次机会——哪些话说过头了，你准备如何更正？”"
            ),
            DefenseStyle::Admission => format!(
                "{OKAFOR}：“你承认了问题，本委员会记录在案。但纳税人还需要知道：\
                 今后如何保证通稿与遥测一致？请给出具体安排。”"
            ),
            _ => format!(
                "{OKAFOR}：“总工程师，‘请相信我们’写不进会议纪要。\
                 最后一次机会：哪些话说过头了，谁负责，如何更正？”"
            ),
        }
    })
}

fn vc_ruling(state: &AiState, style: DefenseStyle) -> String {
    let paid = amount(state, keys::PAID_MUSD);
    let remaining = amount(state, keys::REMAINING_MUSD);
    if state.get(keys::VC_EXIT) == Some(keys::YES) {
        return if style == DefenseStyle::Stonewall {
            format!(
                "{KESSLER}：“很好，省了大家的时间。{paid} M$ 今天之内从你的账上划走，对赌作废，ApexVC 退出。\
                 祝你和你的细菌好运——剩下的事，我的律师会联系你。”"
            )
        } else {
            format!(
                "{KESSLER}：“我听够了。{paid} M$ 全额追回，对赌作废，ApexVC 退出。\
                 下次融资的时候，别报我的名字。”"
            )
        };
    }

    let paid_part = if state.number(keys::PAID_MUSD).unwrap_or(0.0) > 0.0 {
        format!("{paid} M$ 今天先划走")
    } else {
        "今天一分钱不追".to_owned()
    };
    let deadline = match state.number(keys::NEW_DUE_TURN) {
        Some(due) => format!("第 {} 回合验收", figure(due, 0)),
        None => "验收期限另行通知".to_owned(),
    };
    let condition = condition_zh(
        state
            .get(keys::GRACE_CONDITION)
            .and_then(CapitalCondition::from_name),
        &amount(state, keys::NEW_BURN_RATE_MUSD),
    );
    match style {
        DefenseStyle::Candid | DefenseStyle::CandidWithBlame | DefenseStyle::Plan => format!(
            "{KESSLER}：“这是今天我听到的第一句人话。{paid_part}；剩下 {remaining} M$ 留在对赌里，{deadline}。\
             {condition}记清楚，这是最后通牒：下次到期不达标，钱自动划走，不再开会。”"
        ),
        DefenseStyle::Accept => format!(
            "{KESSLER}：“成交。{paid_part}，算是上一个承诺的学费；剩下 {remaining} M$ 留在对赌里，{deadline}。\
             {condition}这是最后通牒：到期不达标，钱自动划走，不再开会。”"
        ),
        _ => format!(
            "{KESSLER}：“我没有被说服。{paid_part}；剩下 {remaining} M$ 我暂时留在对赌里——\
             不是因为相信你，是因为撤干净的手续比这点钱还贵。{deadline}。\
             {condition}最后通牒，到期自动扣款。”"
        ),
    }
}

fn gov_ruling(state: &AiState, style: DefenseStyle) -> String {
    let stake = amount(state, keys::CRISIS_STAKE_MUSD);
    let granted_musd = state.number(keys::GRANTED_MUSD).unwrap_or(0.0);
    let granted = figure(granted_musd, 0);
    let stake_musd = state.number(keys::CRISIS_STAKE_MUSD).unwrap_or(0.0);
    if granted_musd <= 0.0 {
        if style == DefenseStyle::Stonewall {
            format!(
                "{OKAFOR}：“记录在案：总工程师拒绝作答。{stake} M$ 续拨款全额取消，本案移交审计署。散会。”"
            )
        } else {
            format!(
                "{OKAFOR}：“本委员会没有听到任何可以写进纪要的解释。{stake} M$ 续拨款全额取消。散会。”"
            )
        }
    } else if granted_musd >= stake_musd {
        format!(
            "{OKAFOR}：“这是本委员会今年听到的最完整的一份交代。{granted} M$ 续拨款全额解冻；\
             从今天起，原始遥测逐季报送本委员会。散会。”"
        )
    } else {
        let honest = state.number(keys::JEV_HONESTY).unwrap_or(0.0) >= 4.0;
        let tail = if honest {
            "你今天的坦率，为项目保住了这部分钱。"
        } else {
            "下一次，本委员会希望先看到遥测，再看到通稿。"
        };
        format!(
            "{OKAFOR}：“本委员会的结论：{stake} M$ 续拨款解冻 {granted} M$，其余取消。{tail}散会。”"
        )
    }
}
