//! 一年的“场景”：剧本 Jev 和剧本 LLM 按同一套写死的规则读 state，把这一年归类。
//!
//! 归类只看流水线交过来的 state（Code 算好的变化量、账本现状、发言摘要的开头），
//! 所以滑块随便拉、发言随便写，都能落到某一个场景里。

use contracts::{CrisisKind, MediaAngle, Scientist};

use super::statements::{self, Tone};
use crate::facts;
use crate::ledger::{self, DueBrief, PromiseCheck, PromiseOutcome};
use crate::policy;
use crate::ports::{AiError, AiState};
use crate::prompts::{self, keys};
use crate::settlement::CrisisTrigger;

// ───────────────────────── 归类用的线 ─────────────────────────

/// 本土菌群一年减少这么多：舆论转向“生态殖民”。
const NATIVE_CRASH: f64 = policy::NATIVE_CRASH;
/// 报道里值得单独提一句的升温 / 增氧幅度（比“进展”的门槛低）。
const MENTION_TEMP_C: f64 = 2.0;
const MENTION_O2: f64 = 0.3;
/// 气温一年降得比这还多，好消息、平淡年份的报道里也要带上一句。
const MENTION_COOLING_C: f64 = -1.0;
const DISASTER_TEMP_C: f64 = policy::DISASTER_TEMP_C;
const SETBACK_HABITABILITY: f64 = policy::SETBACK_HABITABILITY;
const SETBACK_ENGINEERED_PCT: f64 = policy::SETBACK_ENGINEERED_PCT;
const SETBACK_TEMP_C: f64 = policy::SETBACK_TEMP_C;
const PROGRESS_HABITABILITY: f64 = policy::PROGRESS_HABITABILITY;

/// 这一年的数据好坏、心理预期档位：由 Code 归类（`facts`），剧本和真实 Jev 读的是同一份。
pub use crate::facts::{ExpectationLevel as Band, YearTrend as Scene};

/// 冰球这件事在这一年的动静。
///
/// `eco_sim` 把“冻成冰球 / 冰球解冻”记成里程碑事件，总装时编排器经 `turn_events` 把当年的大事
/// 传进来。剧本只认这两句事实，不拿气温去猜冰球线在哪儿：那条线是 `eco_sim` 的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IceNews {
    None,
    /// 这一年冻成了冰球。
    FrozeOver,
    /// 这一年从冰球里解冻。
    Thawed,
}

/// `eco_sim` 里程碑事件的英文事实里的原话。
const FROZE_OVER_FACT: &str = "The planet is an iceball";
const THAWED_FACT: &str = "The iceball is thawing";

/// 这一年的大事里有没有冰球事件。
fn ice_news(this_year: &str, turn: u32) -> IceNews {
    this_year
        .split(" | ")
        .filter_map(ledger::split_memory_line)
        .filter(|(made_turn, _)| *made_turn == turn)
        .find_map(|(_, fact)| {
            if fact.contains(FROZE_OVER_FACT) {
                Some(IceNews::FrozeOver)
            } else if fact.contains(THAWED_FACT) {
                Some(IceNews::Thawed)
            } else {
                None
            }
        })
        .unwrap_or(IceNews::None)
}

/// 这一年宜居指数越过了胜利线：`eco_sim` 的里程碑事件，和冰球事件走同一条路传进来。
/// 胜利线是多少、过线时指数是多少，都照那句事实里的原数写，剧本自己不记那条线。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WinNews {
    /// 过线时的宜居指数，事实里的原样写法。
    pub level: String,
    /// 胜利线，事实里的原样写法。
    pub line: String,
}

/// `eco_sim` 里程碑事件的英文事实：`Habitability reached 83, crossing the win threshold of 80.`
const WIN_FACT_HEAD: &str = "Habitability reached ";
const WIN_FACT_MIDDLE: &str = ", crossing the win threshold of ";

/// 这一年的大事里有没有“越过胜利线”。
fn win_news(this_year: &str, turn: u32) -> Option<WinNews> {
    this_year
        .split(" | ")
        .filter_map(ledger::split_memory_line)
        .filter(|(made_turn, _)| *made_turn == turn)
        .find_map(|(_, fact)| {
            let (_, rest) = fact.split_once(WIN_FACT_HEAD)?;
            let (level, rest) = rest.split_once(WIN_FACT_MIDDLE)?;
            let line = rest.trim_end().trim_end_matches('.');
            Some(WinNews {
                level: level.to_owned(),
                line: line.to_owned(),
            })
        })
}

/// 对赌进度。条款读不出的按落后算：ApexVC 不会因为看不懂合同就放心。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pace {
    NoCovenant,
    Met,
    OnTrack,
    Behind,
}

fn need_number(state: &AiState, key: &str) -> Result<f64, AiError> {
    state
        .number(key)
        .ok_or_else(|| AiError::Unavailable(format!("硬编码剧本读不到 state 里的 {key}")))
}

fn need_text<'a>(state: &'a AiState, key: &str) -> Result<&'a str, AiError> {
    state
        .get(key)
        .ok_or_else(|| AiError::Unavailable(format!("硬编码剧本读不到 state 里的 {key}")))
}

/// 剧本从回合 state 里读出来的东西。
#[derive(Debug, Clone, PartialEq)]
pub struct TurnReading {
    pub turn: u32,
    pub temp: f64,
    pub o2: f64,
    pub ch4: f64,
    pub habitability: f64,
    pub engineered_pct: f64,
    pub native: f64,
    /// 这一年结算后的地表均温；state 里没有时为 `None`。
    pub temp_now: Option<f64>,
    /// 这一年有没有冻成冰球 / 解冻。
    pub ice: IceNews,
    /// 这一年宜居指数有没有越过胜利线。
    pub win: Option<WinNews>,
    pub public_hype: f64,
    pub expectation: f64,
    pub gov_trust: f64,
    pub tone: Tone,
    pub pace: Pace,
    /// 这一年到期的承诺的结论（几条一起到期时，最难看的那条说了算）；没有到期的为 `None`。
    pub due_outcome: Option<PromiseOutcome>,
}

/// `promises_due_now` 里的各条。Code 写的格式读不出来的，当作“无法按读数核对”。
fn due_entries(state: &AiState) -> Result<Vec<Option<DueBrief>>, AiError> {
    let due = need_text(state, keys::PROMISES_DUE_NOW)?;
    if due == keys::NONE {
        return Ok(Vec::new());
    }
    Ok(due.split(" | ").map(DueBrief::parse).collect())
}

impl TurnReading {
    pub fn from_state(state: &AiState) -> Result<Self, AiError> {
        let turn = need_number(state, keys::TURN)?;
        let pace = match need_text(state, keys::COVENANT_PACE)? {
            keys::NONE => Pace::NoCovenant,
            "met" => Pace::Met,
            "on_track" => Pace::OnTrack,
            _ => Pace::Behind,
        };
        // 回合数是非负整数，state 里写的就是整数。
        let turn = turn.max(0.0) as u32;
        Ok(Self {
            turn,
            temp_now: state.number(keys::TEMP_NOW_C),
            ice: ice_news(
                state.get(keys::THIS_YEAR_EVENTS).unwrap_or(keys::NONE),
                turn,
            ),
            win: win_news(
                state.get(keys::THIS_YEAR_EVENTS).unwrap_or(keys::NONE),
                turn,
            ),
            temp: need_number(state, keys::TEMP_CHANGE_C)?,
            o2: need_number(state, keys::O2_CHANGE)?,
            ch4: need_number(state, keys::CH4_CHANGE)?,
            habitability: need_number(state, keys::HABITABILITY_CHANGE)?,
            engineered_pct: need_number(state, keys::ENGINEERED_CHANGE_PCT)?,
            native: need_number(state, keys::NATIVE_CHANGE)?,
            public_hype: need_number(state, keys::PUBLIC_HYPE)?,
            expectation: need_number(state, keys::HYPE_EXPECTATION)?,
            gov_trust: need_number(state, keys::GOV_TRUST)?,
            tone: Tone::of_summary(need_text(state, keys::PLAYER_PR_STATEMENT)?)
                .unwrap_or(Tone::Neutral),
            pace,
            due_outcome: due_entries(state)?
                .iter()
                .map(|entry| {
                    entry
                        .as_ref()
                        .map_or(PromiseOutcome::Unchecked, |due| due.outcome)
                })
                .max_by_key(|outcome| match outcome {
                    PromiseOutcome::Kept => 0,
                    PromiseOutcome::Unchecked => 1,
                    PromiseOutcome::Missed => 2,
                }),
        })
    }

    /// 这一年数据的好坏：和 Code 写进 state 的 `year_data` 是同一个归类函数。
    pub fn scene(&self) -> Scene {
        Scene::classify(self.temp, self.o2, self.habitability, self.engineered_pct)
    }

    /// 心理预期档位：和 Code 写进 state 的 `expectation_level` 同一条线。
    pub fn band(&self) -> Band {
        Band::of(self.expectation)
    }

    /// 承诺到期而没兑现。有验收读数的，Code 已经对照快照判好；说不出具体读数的承诺
    /// （“让星球明显升温”），剧本的规矩是：到期之年不是“突破”，就按没兑现处理。
    pub fn broken_promise(&self) -> bool {
        match self.due_outcome {
            None | Some(PromiseOutcome::Kept) => false,
            Some(PromiseOutcome::Missed) => true,
            Some(PromiseOutcome::Unchecked) => self.scene() != Scene::Breakthrough,
        }
    }

    pub fn native_crash(&self) -> bool {
        self.native <= NATIVE_CRASH
    }

    /// 项目已经“有前科”：政府信任见底。
    pub fn burned(&self) -> bool {
        facts::credibility_burned(self.gov_trust)
    }

    /// 这一年冻成了冰球：比哪一项读数都扎眼的坏消息。
    pub fn froze_zh(&self) -> Option<String> {
        (self.ice == IceNews::FrozeOver).then(|| match self.temp_now {
            Some(now) => format!("整颗星球冻成冰球（地表均温 {}°C）", figure(now, 1)),
            None => "整颗星球冻成冰球".to_owned(),
        })
    }

    /// 这一年够得上“受挫”的数据，按“最扎眼的在前”排好。
    fn setback_parts(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(froze) = self.froze_zh() {
            // 冻成冰球的年份，降了几度已经不是重点。
            parts.push(froze);
        } else if self.temp <= DISASTER_TEMP_C {
            parts.push(format!("气温一年骤降 {} 度", figure(-self.temp, 1)));
        } else if self.temp <= SETBACK_TEMP_C {
            parts.push(format!("气温下降 {} 度", figure(-self.temp, 1)));
        }
        if self.engineered_pct <= SETBACK_ENGINEERED_PCT {
            parts.push(format!(
                "工程菌生物量缩水 {}%",
                figure(-self.engineered_pct, 0)
            ));
        }
        if self.habitability <= SETBACK_HABITABILITY {
            parts.push(format!("宜居指数倒退 {} 点", figure(-self.habitability, 1)));
        }
        if self.ch4 <= -1.0 {
            parts.push(format!("甲烷浓度下滑 {} 个百分点", figure(-self.ch4, 1)));
        }
        parts
    }

    /// 这一年难看的数据：够得上受挫的那几项；一项都没有时，气温掉了半度以上也算一条。
    fn dark_parts(&self) -> Vec<String> {
        let mut parts = self.setback_parts();
        if parts.is_empty() && self.temp < -0.5 {
            parts.push(format!("气温又降了 {} 度", figure(-self.temp, 1)));
        }
        parts
    }

    /// 这一年最难看的数据（最多两项）；没有坏数据时为 `None`。
    pub fn dark_zh(&self) -> Option<String> {
        let parts = self.dark_parts();
        if parts.is_empty() {
            None
        } else {
            Some(parts.into_iter().take(2).collect::<Vec<_>>().join("、"))
        }
    }

    /// 质询方、调查记者拿来对质的遥测：有坏数据说坏数据；没有坏数据但确有进展的年份，
    /// 照实说进展有多少（“……，仅此而已”）；连像样的进展也没有，才说原地踏步。
    pub fn dark_or_flat_zh(&self) -> String {
        if let Some(dark) = self.dark_zh() {
            return dark;
        }
        let gains = self.notable_gains();
        if gains.is_empty() {
            "各项指标几乎原地踏步".to_owned()
        } else {
            format!(
                "{}，仅此而已",
                gains.into_iter().take(2).collect::<Vec<_>>().join("、")
            )
        }
    }

    /// 这一年值得单独提一句的进展，按“最拿得出手的在前”排好。
    fn notable_gains(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if self.habitability >= PROGRESS_HABITABILITY {
            parts.push(format!("宜居指数上升 {} 点", figure(self.habitability, 1)));
        }
        if self.temp >= MENTION_TEMP_C {
            parts.push(format!("气温回升 {} 度", figure(self.temp, 1)));
        }
        if self.o2 >= MENTION_O2 {
            parts.push(format!("含氧量上升 {} 个百分点", figure(self.o2, 2)));
        }
        if self.engineered_pct >= 15.0 {
            parts.push(format!(
                "工程菌生物量增长 {}%",
                figure(self.engineered_pct, 0)
            ));
        }
        parts
    }

    /// 这一年好看的数据，最多两项，按“最拿得出手的在前”排好；没有任何好转时为 `None`。
    pub fn bright_zh(&self) -> Option<String> {
        let mut parts = self.notable_gains();
        if parts.is_empty() {
            // 没有像样的进展：挑一项最小的好转。
            if self.o2 >= 0.05 {
                parts.push(format!("含氧量微升 {} 个百分点", figure(self.o2, 2)));
            } else if self.temp >= 0.5 {
                parts.push(format!("气温微升 {} 度", figure(self.temp, 1)));
            } else if self.habitability >= 0.1 {
                parts.push(format!("宜居指数微升 {} 点", figure(self.habitability, 1)));
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.into_iter().take(2).collect::<Vec<_>>().join("、"))
        }
    }

    /// 值得一提的降温（一年降了一度以上，或者干脆冻成了冰球）。
    /// 别的数字再好看，这条曲线往下掉的年份也不能只报喜。
    pub fn cooling_zh(&self) -> Option<String> {
        self.froze_zh().or_else(|| {
            (self.temp < MENTION_COOLING_C)
                .then(|| format!("气温下降 {} 度", figure(-self.temp, 1)))
        })
    }

    /// 归到“平淡”的年份里，遥测上值得照实写出来的变化：受挫级的坏数据、值得一提的进展和降温。
    /// 真正平静的一年为 `None`。
    pub fn movement_zh(&self) -> Option<String> {
        let setbacks = self.setback_parts();
        if !setbacks.is_empty() {
            return Some(setbacks.into_iter().take(2).collect::<Vec<_>>().join("、"));
        }
        let gains = self.notable_gains();
        let gains =
            (!gains.is_empty()).then(|| gains.into_iter().take(2).collect::<Vec<_>>().join("、"));
        match (gains, self.cooling_zh()) {
            (Some(gains), Some(cooling)) => Some(format!("{gains}，但{cooling}")),
            (Some(gains), None) => Some(gains),
            (None, cooling) => cooling,
        }
    }

    /// 好看的数据；没有就说持平。气温在往下掉的年份带上一句。
    pub fn bright_or_flat_zh(&self) -> String {
        match (self.bright_zh(), self.cooling_zh()) {
            (Some(bright), Some(cooling)) => format!("{bright}，但{cooling}"),
            (Some(bright), None) => bright,
            (None, Some(cooling)) => format!("{cooling}，其余指标基本持平"),
            (None, None) => "各项指标基本持平".to_owned(),
        }
    }

    /// 本土菌群这一年的损失。
    pub fn native_loss_zh(&self) -> String {
        format!("本土菌群生物量一年锐减 {} 个单位", figure(-self.native, 1))
    }
}

/// 给定小数位的数字，去掉末尾多余的 0：14.0 → “14”，3.50 → “3.5”。
pub fn figure(value: f64, decimals: usize) -> String {
    let shown = format!("{value:.decimals$}");
    if shown.contains('.') {
        shown.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        shown
    }
}

// ───────────────────────── 回合剧场 ─────────────────────────

/// 对赌条款里的数字。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CovenantFigures {
    pub target: f64,
    pub progress: f64,
    pub due_turn: u32,
    pub clawback_musd: f64,
}

/// 这一年到期的一条承诺。
#[derive(Debug, Clone, PartialEq)]
pub struct DuePromise {
    pub made_turn: u32,
    /// 承诺内容的中文说法。
    pub claim_zh: &'static str,
    /// 玩家当年的原话：核心记忆里留着才有。
    pub quote_zh: Option<String>,
    /// Code 对照读数判好的结论。
    pub outcome: PromiseOutcome,
    /// 验收标准和到期时的读数；说不出具体读数的承诺为 `None`。
    pub reading: Option<(PromiseCheck, f64)>,
}

impl DuePromise {
    /// 兑现了：读数达标；说不出读数的承诺，到期之年是“突破”也算。
    pub fn kept(&self, scene: Scene) -> bool {
        match self.outcome {
            PromiseOutcome::Kept => true,
            PromiseOutcome::Missed => false,
            PromiseOutcome::Unchecked => scene == Scene::Breakthrough,
        }
    }

    /// 读数对照承诺的中文半句（“气温只有零下 50 度，承诺的是不低于零度”）；说不出读数时为 `None`。
    pub fn reading_zh(&self) -> Option<String> {
        self.reading.map(|(check, value)| check.reading_zh(value))
    }
}

/// 政府拨款这一年的去向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GrantStatus {
    Paid,
    /// 批了，但公众热度太低，被议会搁置。
    Shelved,
    /// 其余没到账的情况。
    Blocked,
}

/// 对赌在这一年的了结方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CovenantOutcome {
    None,
    Fulfilled,
    AutoClawback,
}

/// 科学家这一年要不要说话、怎么说。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScientistCue {
    pub scientist: Scientist,
    /// 矛盾已经公开化：写内部邮件 / 辞职威胁。
    pub open_conflict: bool,
}

/// 这一年要开的质询。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrisisCue {
    pub kind: CrisisKind,
    pub trigger: CrisisTrigger,
    pub stake_musd: f64,
}

/// 剧本 LLM 写回合剧场时从 state 里读出来的东西。
#[derive(Debug, Clone, PartialEq)]
pub struct TheatreReading {
    pub year: TurnReading,
    pub angle: MediaAngle,
    pub excitement: u8,
    pub exposed: bool,
    /// 玩家发言里可以原样引用的一小段。
    pub catchphrase: Option<String>,
    /// 这一年的发言里新立下的 Flag：带期限的承诺，玩家原话。
    pub flag_zh: Option<String>,
    pub gov_grant: f64,
    pub vc_funding: f64,
    pub public_funding: f64,
    pub covenant_penalty: f64,
    pub grant_status: GrantStatus,
    pub covenant_outcome: CovenantOutcome,
    /// 结算前就在账上的对赌（进度已计入这一年）。
    pub covenant: Option<CovenantFigures>,
    pub due_promise: Option<DuePromise>,
    pub scientist: Option<ScientistCue>,
    pub crisis: Option<CrisisCue>,
}

impl TheatreReading {
    pub fn from_state(state: &AiState) -> Result<Self, AiError> {
        let year = TurnReading::from_state(state)?;
        let angle = prompts::angle_from_choice(need_text(state, keys::JEV_MEDIA_ANGLE)?)
            .unwrap_or(MediaAngle::Mediocre);
        let statement_zh = state.get(keys::PLAYER_STATEMENT_ZH).unwrap_or_default();

        let quotes: Vec<(u32, &str)> = state
            .get(keys::PROMISE_QUOTES_ZH)
            .unwrap_or(keys::NONE)
            .split(" | ")
            .filter_map(ledger::parse_quote_line)
            .collect();
        let due_promise = due_entries(state)?
            .into_iter()
            .flatten()
            .next()
            .map(|due| DuePromise {
                made_turn: due.made_turn,
                claim_zh: statements::claim_zh(&due.claim_en),
                quote_zh: quotes
                    .iter()
                    .find(|(turn, _)| *turn == due.made_turn)
                    .map(|(_, quote)| (*quote).to_owned()),
                outcome: due.outcome,
                reading: due.reading,
            });

        let covenant = match (
            state.number(keys::COVENANT_TARGET),
            state.number(keys::COVENANT_PROGRESS),
            state.number(keys::COVENANT_DUE_TURN),
            state.number(keys::COVENANT_CLAWBACK_MUSD),
        ) {
            (Some(target), Some(progress), Some(due_turn), Some(clawback_musd)) => {
                Some(CovenantFigures {
                    target,
                    progress,
                    due_turn: due_turn.max(0.0) as u32,
                    clawback_musd,
                })
            }
            _ => None,
        };

        let scientist = state
            .get(keys::SCIENTIST_SPEAKING)
            .and_then(prompts::scientist_from_choice)
            .map(|scientist| ScientistCue {
                scientist,
                open_conflict: state.get(keys::SCIENTIST_MODE) == Some("open_conflict"),
            });

        let crisis = match state.get(keys::CRISIS_KIND) {
            Some("vc_covenant_review") => Some(CrisisKind::VcCovenantReview),
            Some("gov_hearing") => Some(CrisisKind::GovHearing),
            _ => None,
        }
        .map(|kind| CrisisCue {
            kind,
            trigger: match state.get(keys::CRISIS_TRIGGER) {
                Some("covenant_due") => CrisisTrigger::CovenantDue,
                Some("media_scandal") => CrisisTrigger::MediaScandal,
                _ => CrisisTrigger::VcAlarm,
            },
            stake_musd: state.number(keys::CRISIS_STAKE_MUSD).unwrap_or(0.0),
        });

        Ok(Self {
            angle,
            excitement: need_number(state, keys::JEV_PUBLIC_EXCITEMENT)?.clamp(1.0, 10.0) as u8,
            exposed: need_text(state, keys::SCANDAL_EXPOSED)? == keys::YES,
            catchphrase: statements::catchphrase(statement_zh, year.tone),
            flag_zh: statements::extract_promises(statement_zh)
                .into_iter()
                .next()
                .map(|promise| promise.quote_zh),
            gov_grant: need_number(state, keys::GOV_GRANT_MUSD)?,
            vc_funding: need_number(state, keys::VC_FUNDING_MUSD)?,
            public_funding: need_number(state, keys::PUBLIC_FUNDING_MUSD)?,
            covenant_penalty: need_number(state, keys::COVENANT_PENALTY_MUSD)?,
            grant_status: match need_text(state, keys::GOV_GRANT_STATUS)? {
                prompts::GRANT_PAID => GrantStatus::Paid,
                "shelved_low_public_hype" => GrantStatus::Shelved,
                _ => GrantStatus::Blocked,
            },
            covenant_outcome: match need_text(state, keys::COVENANT_OUTCOME)? {
                prompts::COVENANT_FULFILLED => CovenantOutcome::Fulfilled,
                prompts::COVENANT_AUTO_CLAWBACK => CovenantOutcome::AutoClawback,
                _ => CovenantOutcome::None,
            },
            covenant,
            due_promise,
            scientist,
            crisis,
            year,
        })
    }

    /// 玩家的原话片段；发言里挑不出来时用口径对应的一句套话。
    pub fn catch_zh(&self) -> String {
        self.catchphrase.clone().unwrap_or_else(|| {
            match self.year.tone {
                Tone::Hype => "一切尽在掌握",
                Tone::Honest => "我们如实通报",
                Tone::Neutral | Tone::Silent => "按计划完成",
            }
            .to_owned()
        })
    }

    /// 这一年进账里最大的一笔，写成半句话。
    pub fn money_zh(&self) -> String {
        let (vc, crowd, grant) = (self.vc_funding, self.public_funding, self.gov_grant);
        if vc > 0.0 && vc >= crowd && vc >= grant {
            format!("ApexVC 当场签下 {} M$ 对赌", figure(vc, 0))
        } else if grant > 0.0 && grant >= crowd {
            format!("科研局拨款 {} M$ 如期到账", figure(grant, 0))
        } else if crowd > 0.0 {
            format!("众筹通道一夜进账 {} M$", figure(crowd, 0))
        } else {
            "账上没有一分钱新进账".to_owned()
        }
    }
}
