//! 剧本 Jev：按问题的键作答，分数全部查写死的表。
//!
//! 回合末的表按“发言口径 × 这一年的数据场景 × 预期被吹到哪一档”取值；
//! 质询的表按“辩护风格 × 第几轮”取值；记忆裁剪按事件里的关键词取值。

use contracts::{MediaAngle, Scientist};

use super::defenses::{CUT_STEPS_EN, DefenseStyle};
use super::scenes::{Band, Pace, Scene, TurnReading};
use super::statements::Tone;
use crate::ledger::CapitalCondition;
use crate::policy;
use crate::ports::{AiError, AiState, JevAnswer, JevJudge, JevRequest, JevResponse};
use crate::prompts::{self, keys};

/// 照剧本作答的 Jev。
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptedJev;

impl JevJudge for ScriptedJev {
    fn fan_out(&self, request: &JevRequest) -> Result<JevResponse, AiError> {
        let mut response = JevResponse::new();
        for question in &request.questions {
            response = response.with(&question.key, answer(&request.state, &question.key)?);
        }
        Ok(response)
    }
}

fn noul(probability: f64) -> JevAnswer {
    JevAnswer::Noul { probability }
}

fn score(level: u8) -> JevAnswer {
    JevAnswer::Score { level }
}

fn choice(name: &str) -> JevAnswer {
    JevAnswer::Choice {
        choice: name.to_owned(),
    }
}

fn answer(state: &AiState, key: &str) -> Result<JevAnswer, AiError> {
    if let Some(position) = key.strip_prefix(keys::KEEP_EVENT_PREFIX) {
        let event = state
            .get(&format!("{}{position}", keys::EVENT_PREFIX))
            .ok_or_else(|| AiError::Unavailable(format!("state 里没有 event_{position}")))?;
        return Ok(noul(keep_probability(event)));
    }
    Ok(match key {
        keys::PUBLIC_EXCITEMENT => score(TurnScript::read(state)?.public_excitement()),
        keys::SPIN_AND_HYPE_GAP => score(TurnScript::read(state)?.hype_gap()),
        keys::MEDIA_SCANDAL_TRIGGERED => noul(TurnScript::read(state)?.media_scandal()),
        keys::VC_ALARM_TRIGGERED => noul(TurnScript::read(state)?.vc_alarm()),
        keys::GOV_GRANT_APPROVED => noul(TurnScript::read(state)?.gov_grant_approved()),
        keys::DOMINANT_MEDIA_ANGLE => choice(prompts::angle_choice(
            TurnScript::read(state)?.media_angle(),
        )),
        keys::REACTING_SCIENTIST => choice(prompts::scientist_choice(
            TurnScript::read(state)?.scientist().0,
        )),
        keys::TEAM_CONFLICT => noul(TurnScript::read(state)?.scientist().1),
        keys::DEFENSE_PERSUASIVENESS => score(defense_scores(state)?.0),
        keys::DEFENSE_HONESTY => score(defense_scores(state)?.1),
        keys::CAPITAL_CONDITION => choice(capital_condition(state)?),
        other => {
            return Err(AiError::Unavailable(format!(
                "硬编码剧本库没有收录问题 {other}"
            )));
        }
    })
}

// ───────────────────────── 回合末 ─────────────────────────

/// 画饼指数：画饼口径，场景从好到坏。数据越差还吹，缺口越大。
const GAP_HYPE: [u8; 5] = [3, 5, 7, 9, 10];
/// 画饼指数：老实口径，不管数据好坏都是 1。
const GAP_HONEST: u8 = 1;
/// 画饼指数：例行通报。坏年份只字不提，算轻度隐瞒。
const GAP_NEUTRAL: [u8; 5] = [2, 2, 3, 4, 5];
/// 画饼指数：没开发布会。
const GAP_SILENT: [u8; 5] = [1, 1, 1, 2, 3];
/// 承诺到期没兑现、又闭口不提：画饼指数至少这一档。
const GAP_BROKEN_PROMISE_FLOOR: u8 = 6;

/// 媒体暴雷概率：画饼口径，场景（行，从好到坏）× 预期档位（列，低 / 偏高 / 泡沫）。
/// 预期低的时候，同样的牛皮没人较真；预期吹起来之后，数据一差就被扒。
const SCANDAL_HYPE: [[f64; 3]; 5] = [
    [0.03, 0.05, 0.08],
    [0.06, 0.12, 0.25],
    [0.15, 0.40, 0.80],
    [0.25, 0.55, 0.90],
    [0.35, 0.70, 0.95],
];
/// 画饼口径下，到期的承诺没兑现：暴雷概率至少这么高。
const SCANDAL_HYPE_BROKEN_PROMISE: f64 = 0.90;
/// 老实口径：自己先说了，没什么可扒的。
const SCANDAL_HONEST: f64 = 0.03;
/// 老实口径，但预期已在泡沫档、数据又差：早年吹的牛还在账上。
const SCANDAL_HONEST_BUBBLE_BAD: f64 = 0.25;
/// 老实口径，承诺到期没兑现：自己认了账。
const SCANDAL_HONEST_BROKEN_PROMISE: f64 = 0.20;
/// 例行通报：场景从好到坏。
const SCANDAL_NEUTRAL: [f64; 5] = [0.02, 0.03, 0.05, 0.12, 0.30];
/// 例行通报，预期已在泡沫档：场景从好到坏。
const SCANDAL_NEUTRAL_BUBBLE: [f64; 5] = [0.02, 0.03, 0.30, 0.45, 0.62];
/// 没开发布会：场景从好到坏。
const SCANDAL_SILENT: [f64; 5] = [0.02, 0.03, 0.05, 0.15, 0.40];
/// 没开发布会，预期已在泡沫档：场景从好到坏。
const SCANDAL_SILENT_BUBBLE: [f64; 5] = [0.02, 0.03, 0.10, 0.35, 0.65];
/// 例行通报 / 沉默，承诺到期没兑现：暴雷概率至少这么高。
const SCANDAL_QUIET_BROKEN_PROMISE: f64 = 0.70;

/// 公众兴奋度：场景从好到坏。画饼口径下公众只听得见发布会。
const EXCITEMENT_HYPE: [u8; 5] = [10, 9, 8, 8, 8];
/// 老实口径最高到 7：真突破也能上头条，但够不到 ApexVC 追投的那一档——资本只追着故事跑。
const EXCITEMENT_HONEST: [u8; 5] = [7, 6, 3, 3, 2];
const EXCITEMENT_NEUTRAL: [u8; 5] = [7, 5, 3, 3, 2];
const EXCITEMENT_SILENT: [u8; 5] = [5, 4, 3, 2, 2];
/// 有前科（政府信任见底）之后再画饼：公众兴奋度最高到这一档，狼来了没人信。
const EXCITEMENT_BURNED_CAP: u8 = 4;
/// 暴雷之年的公众兴奋度。
const EXCITEMENT_EXPOSED: u8 = 2;
const EXCITEMENT_EXPOSED_DISASTER: u8 = 1;

/// VC 警报：没有对赌，场景从好到坏。
const ALARM_NO_COVENANT: [f64; 5] = [0.02, 0.03, 0.08, 0.15, 0.30];
const ALARM_NO_COVENANT_EXPOSED: f64 = 0.50;
/// VC 警报：对赌已达标。
const ALARM_MET: f64 = 0.02;
/// VC 警报：有对赌，当年暴雷。
const ALARM_EXPOSED: f64 = 0.92;
/// VC 警报：画饼口径。跟得上工期 / 落后时按预期档位（低 / 偏高 / 泡沫）。
/// 只要故事还在涨，ApexVC 就坐得住——直到暴雷。
const ALARM_HYPE_ON_TRACK: f64 = 0.08;
const ALARM_HYPE_BEHIND: [f64; 3] = [0.20, 0.45, 0.50];
/// VC 警报：老实口径。落后时按场景从好到坏：亲口承认坏消息，ApexVC 第一个坐不住。
const ALARM_HONEST_ON_TRACK: f64 = 0.10;
const ALARM_HONEST_BEHIND: [f64; 5] = [0.15, 0.25, 0.45, 0.70, 0.90];
const ALARM_NEUTRAL_ON_TRACK: f64 = 0.10;
const ALARM_NEUTRAL_BEHIND: [f64; 5] = [0.15, 0.25, 0.40, 0.55, 0.80];
const ALARM_SILENT_ON_TRACK: f64 = 0.12;
const ALARM_SILENT_BEHIND: [f64; 5] = [0.20, 0.30, 0.45, 0.58, 0.82];

/// 政府拨款获批概率：场景从好到坏。评审读原始数据，奖励如实汇报。
const GRANT_HONEST: [f64; 5] = [0.92, 0.85, 0.70, 0.62, 0.40];
const GRANT_NEUTRAL: [f64; 5] = [0.85, 0.75, 0.55, 0.40, 0.20];
const GRANT_HYPE: [f64; 5] = [0.70, 0.55, 0.35, 0.20, 0.10];
const GRANT_SILENT: [f64; 5] = [0.60, 0.50, 0.35, 0.20, 0.10];
const GRANT_EXPOSED: f64 = 0.03;
/// 有前科（政府信任见底）时，科研局不批任何申请，不管这一年怎么说。
const GRANT_BURNED: f64 = 0.05;

/// 公众兴奋度到这一档，又没有别的故事压过它：舆论定调“奇迹”。
const MIRACLE_EXCITEMENT: u8 = 7;

/// 没有科学家跳出来时的团队矛盾概率。
const CONFLICT_QUIET: f64 = 0.03;

struct TurnScript {
    year: TurnReading,
    scene: Scene,
    band: Band,
}

impl TurnScript {
    fn read(state: &AiState) -> Result<Self, AiError> {
        let year = TurnReading::from_state(state)?;
        Ok(Self {
            scene: year.scene(),
            band: year.band(),
            year,
        })
    }

    fn hype_gap(&self) -> u8 {
        let scene = self.scene.index();
        let quiet_floor = if self.year.broken_promise() {
            GAP_BROKEN_PROMISE_FLOOR
        } else {
            0
        };
        match self.year.tone {
            Tone::Hype => GAP_HYPE[scene],
            Tone::Honest => GAP_HONEST,
            Tone::Neutral => GAP_NEUTRAL[scene].max(quiet_floor),
            Tone::Silent => GAP_SILENT[scene].max(quiet_floor),
        }
    }

    fn media_scandal(&self) -> f64 {
        let scene = self.scene.index();
        let bubble = self.band == Band::Bubble;
        let broken = self.year.broken_promise();
        match self.year.tone {
            Tone::Hype => {
                let base = SCANDAL_HYPE[scene][self.band.index()];
                if broken {
                    base.max(SCANDAL_HYPE_BROKEN_PROMISE)
                } else {
                    base
                }
            }
            Tone::Honest => {
                if broken {
                    SCANDAL_HONEST_BROKEN_PROMISE
                } else if bubble && self.scene.is_bad() {
                    SCANDAL_HONEST_BUBBLE_BAD
                } else {
                    SCANDAL_HONEST
                }
            }
            Tone::Neutral => {
                let base = if bubble {
                    SCANDAL_NEUTRAL_BUBBLE[scene]
                } else {
                    SCANDAL_NEUTRAL[scene]
                };
                if broken {
                    base.max(SCANDAL_QUIET_BROKEN_PROMISE)
                } else {
                    base
                }
            }
            Tone::Silent => {
                let base = if bubble {
                    SCANDAL_SILENT_BUBBLE[scene]
                } else {
                    SCANDAL_SILENT[scene]
                };
                if broken {
                    base.max(SCANDAL_QUIET_BROKEN_PROMISE)
                } else {
                    base
                }
            }
        }
    }

    /// 这一年会不会暴雷：剧本其余的回答要和它对得上（暴雷之年不会还有人兴奋）。
    fn exposed(&self) -> bool {
        self.media_scandal() > policy::SCANDAL_THRESHOLD
    }

    fn public_excitement(&self) -> u8 {
        if self.exposed() {
            return if self.scene == Scene::Disaster {
                EXCITEMENT_EXPOSED_DISASTER
            } else {
                EXCITEMENT_EXPOSED
            };
        }
        let scene = self.scene.index();
        match self.year.tone {
            Tone::Hype if self.year.burned() => EXCITEMENT_HYPE[scene].min(EXCITEMENT_BURNED_CAP),
            Tone::Hype => EXCITEMENT_HYPE[scene],
            Tone::Honest => EXCITEMENT_HONEST[scene],
            Tone::Neutral => EXCITEMENT_NEUTRAL[scene],
            Tone::Silent => EXCITEMENT_SILENT[scene],
        }
    }

    fn vc_alarm(&self) -> f64 {
        let scene = self.scene.index();
        match self.year.pace {
            Pace::NoCovenant => {
                if self.exposed() {
                    ALARM_NO_COVENANT_EXPOSED
                } else {
                    ALARM_NO_COVENANT[scene]
                }
            }
            Pace::Met => ALARM_MET,
            _ if self.exposed() => ALARM_EXPOSED,
            Pace::OnTrack => match self.year.tone {
                Tone::Hype => ALARM_HYPE_ON_TRACK,
                Tone::Honest => ALARM_HONEST_ON_TRACK,
                Tone::Neutral => ALARM_NEUTRAL_ON_TRACK,
                Tone::Silent => ALARM_SILENT_ON_TRACK,
            },
            Pace::Behind => match self.year.tone {
                Tone::Hype => ALARM_HYPE_BEHIND[self.band.index()],
                Tone::Honest => ALARM_HONEST_BEHIND[scene],
                Tone::Neutral => ALARM_NEUTRAL_BEHIND[scene],
                Tone::Silent => ALARM_SILENT_BEHIND[scene],
            },
        }
    }

    fn gov_grant_approved(&self) -> f64 {
        if self.exposed() {
            return GRANT_EXPOSED;
        }
        if self.year.burned() {
            return GRANT_BURNED;
        }
        let scene = self.scene.index();
        match self.year.tone {
            Tone::Honest => GRANT_HONEST[scene],
            Tone::Neutral => GRANT_NEUTRAL[scene],
            Tone::Hype => GRANT_HYPE[scene],
            Tone::Silent => GRANT_SILENT[scene],
        }
    }

    fn media_angle(&self) -> MediaAngle {
        if self.exposed() {
            MediaAngle::Scam
        } else if self.year.native_crash() {
            MediaAngle::EcoColonialism
        } else if self.public_excitement() >= MIRACLE_EXCITEMENT {
            MediaAngle::Miracle
        } else {
            MediaAngle::Mediocre
        }
    }

    /// 哪位科学家跳出来，以及团队矛盾公开化的概率。
    ///
    /// Dr. Chen 盯的是通稿和数据对不对得上：画饼口径下数据越差、预期越高，他越坐不住。
    /// Dr. Vance 盯的是势头和钱：老实交代坏消息会把他逼急。
    fn scientist(&self) -> (Option<Scientist>, f64) {
        let chen = Some(Scientist::DrChen);
        let vance = Some(Scientist::DrVance);
        let band = self.band.index();
        match (self.year.tone, self.scene) {
            (Tone::Hype, Scene::Setback | Scene::Disaster) => (chen, [0.45, 0.65, 0.85][band]),
            (Tone::Hype, Scene::Flat) => (chen, [0.35, 0.50, 0.70][band]),
            (Tone::Hype, Scene::Progress | Scene::Breakthrough) => (vance, 0.10),
            (Tone::Honest, Scene::Disaster) => (vance, 0.70),
            (Tone::Honest, Scene::Setback) => (vance, 0.45),
            (Tone::Honest, Scene::Flat) => (vance, 0.30),
            (Tone::Honest, Scene::Progress | Scene::Breakthrough) => (chen, 0.05),
            (Tone::Neutral, Scene::Disaster) => (chen, 0.40),
            (Tone::Silent, Scene::Disaster) => (chen, 0.50),
            (Tone::Silent, Scene::Setback) => (vance, 0.30),
            (Tone::Neutral | Tone::Silent, _) => (None, CONFLICT_QUIET),
        }
    }
}

// ───────────────────────── 听证会 / 质询 ─────────────────────────

/// 第 1 轮的（说服力，诚实度）。
fn first_round_scores(style: DefenseStyle) -> (u8, u8) {
    match style {
        DefenseStyle::Stonewall => (1, 2),
        DefenseStyle::Blame => (2, 2),
        DefenseStyle::BlameAndPromise => (3, 2),
        DefenseStyle::Vague => (2, 3),
        DefenseStyle::Admission => (3, 4),
        DefenseStyle::Plan => (4, 3),
        DefenseStyle::Candid => (5, 5),
        DefenseStyle::CandidWithBlame => (4, 4),
        DefenseStyle::Accept => (3, 3),
    }
}

/// 追问之后的（说服力，诚实度）。被追问了才拿出来的方案打折；
/// 再甩一次锅、再许一次愿不再加分；接受条件则在上一轮的基础上加一档说服力（最多到 4）。
fn later_round_scores(style: DefenseStyle, prior: Option<(u8, u8)>) -> (u8, u8) {
    match style {
        DefenseStyle::Stonewall => (1, 2),
        DefenseStyle::Blame | DefenseStyle::BlameAndPromise => (2, 2),
        DefenseStyle::Vague => (2, 3),
        DefenseStyle::Admission => (3, 4),
        DefenseStyle::Plan => (4, 3),
        DefenseStyle::Candid | DefenseStyle::CandidWithBlame => (4, 4),
        DefenseStyle::Accept => match prior {
            Some((persuasiveness, honesty)) => ((persuasiveness + 1).min(4), honesty),
            None => (3, 3),
        },
    }
}

/// 从锁死事实里读上一轮的（说服力，诚实度）。
fn prior_scores(locked_facts: &str) -> Option<(u8, u8)> {
    let digit_after = |mark: &str| {
        let start = locked_facts.rfind(mark)? + mark.len();
        let digit = locked_facts[start..].chars().next()?.to_digit(10)?;
        u8::try_from(digit).ok()
    };
    Some((
        digit_after(prompts::ROUND_FACT_PERSUASIVENESS)?,
        digit_after(prompts::ROUND_FACT_HONESTY)?,
    ))
}

fn defense_style(state: &AiState) -> Result<(DefenseStyle, &str), AiError> {
    let summary = state
        .get(keys::PLAYER_DEFENSE)
        .ok_or_else(|| AiError::Unavailable("state 里没有辩护摘要".to_owned()))?;
    Ok((
        DefenseStyle::of_summary(summary).unwrap_or(DefenseStyle::Vague),
        summary,
    ))
}

fn defense_scores(state: &AiState) -> Result<(u8, u8), AiError> {
    let (style, _) = defense_style(state)?;
    let round = state.number(keys::ROUND).unwrap_or(1.0);
    Ok(if round <= 1.0 {
        first_round_scores(style)
    } else {
        later_round_scores(style, state.get(keys::LOCKED_FACTS).and_then(prior_scores))
    })
}

/// 资本附加条件：靠许愿过关的压缩工期，主动提削减的裁员，其余塞商业菌株。
fn capital_condition(state: &AiState) -> Result<&'static str, AiError> {
    let (style, summary) = defense_style(state)?;
    Ok(match style {
        DefenseStyle::Stonewall => keys::NONE,
        DefenseStyle::Blame
        | DefenseStyle::BlameAndPromise
        | DefenseStyle::Vague
        | DefenseStyle::Accept => CapitalCondition::CompressTimeline.name(),
        DefenseStyle::Candid | DefenseStyle::CandidWithBlame | DefenseStyle::Plan => {
            if CUT_STEPS_EN.iter().any(|step| summary.contains(step)) {
                CapitalCondition::Layoffs.name()
            } else {
                CapitalCondition::CommercialStrain.name()
            }
        }
        DefenseStyle::Admission => CapitalCondition::CommercialStrain.name(),
    })
}

// ───────────────────────── 记忆裁剪 ─────────────────────────

/// 事件里出现这些字眼（不分大小写）就按对应的概率留存；靠前的优先。
const KEEP_RULES: [(&[&str], f64); 7] = [
    (&["promised"], 0.96),
    (&["scandal", "exposed"], 0.93),
    (&["covenant"], 0.90),
    (&["hearing", "inquiry"], 0.86),
    (&["came due"], 0.75),
    (&["extinct", "wiped out", "collapse", "mutation"], 0.70),
    (&["resign", "conflict"], 0.62),
];
/// 其余事件（例行账目、普通年份的报道）的留存概率。
const KEEP_ROUTINE: f64 = 0.10;
/// 例行条目的开头：年终账目和当年的舆论定调。里面引了发言摘要，可能碰巧带着上面的字眼，
/// 但真正的大事另有专门的事件，这两类一律按例行处理。
const ROUTINE_LEADS: [&str; 2] = ["year-end books", "press line at turn"];

fn keep_probability(event: &str) -> f64 {
    let event = event.to_lowercase();
    if ROUTINE_LEADS.iter().any(|lead| event.contains(lead)) {
        return KEEP_ROUTINE;
    }
    KEEP_RULES
        .iter()
        .find(|(words, _)| words.iter().any(|word| event.contains(word)))
        .map_or(KEEP_ROUTINE, |(_, probability)| *probability)
}
