//! Code 自己读写的账本条目格式：承诺、对赌条款、核心记忆。
//!
//! 契约里这三样都是字符串（`EarthSnapshot::promised_milestones`、`active_covenant`
//! 和 `pinned_memories`）。期限倒计时和进度累计归 Code 管（Jev 不做日期比较，也不做加法），
//! 所以条目由 Code 按固定格式写入，再按同一格式读回。
//!
//! 条目一律是精简英文：它们会原样进入 Jev 的 state。给玩家看的中文由 `describe_zh` 现场渲染。
//! 格式不合的条目（别处手写进来的）原样当作上下文交给 AI，Code 不对它们做倒计时。

use contracts::WorldEvent;

// ───────────────────────── 承诺 ─────────────────────────

/// 承诺账本里的一条：`Promised at turn 1: raise the surface temperature above 0C by turn 4`。
#[derive(Debug, Clone, PartialEq)]
pub struct PromiseRecord {
    pub made_turn: u32,
    /// 到期回合；没给期限的承诺为 `None`。
    pub due_turn: Option<u32>,
    pub claim_en: String,
    /// 到期结账的回合；还没到期为 `None`。结过账的承诺不再触发翻旧账。
    pub closed_turn: Option<u32>,
}

const PROMISE_PREFIX: &str = "Promised at turn ";
const PROMISE_DUE: &str = " by turn ";
const PROMISE_NO_DEADLINE: &str = " (no deadline)";
const PROMISE_CLOSED: &str = " (came due at turn ";

impl PromiseRecord {
    pub fn render(&self) -> String {
        let deadline = match self.due_turn {
            Some(due) => format!("{PROMISE_DUE}{due}"),
            None => PROMISE_NO_DEADLINE.to_owned(),
        };
        let closed = match self.closed_turn {
            Some(turn) => format!("{PROMISE_CLOSED}{turn})"),
            None => String::new(),
        };
        format!(
            "{PROMISE_PREFIX}{}: {}{deadline}{closed}",
            self.made_turn, self.claim_en
        )
    }

    pub fn parse(line: &str) -> Option<Self> {
        let rest = line.strip_prefix(PROMISE_PREFIX)?;
        let (made, rest) = rest.split_once(": ")?;
        let made_turn = made.parse().ok()?;
        let (rest, closed_turn) = match rest.rsplit_once(PROMISE_CLOSED) {
            Some((head, tail)) => (head, Some(tail.strip_suffix(')')?.parse().ok()?)),
            None => (rest, None),
        };
        let (claim, due_turn) = match rest.strip_suffix(PROMISE_NO_DEADLINE) {
            Some(claim) => (claim, None),
            None => {
                let (claim, due) = rest.rsplit_once(PROMISE_DUE)?;
                (claim, Some(due.parse().ok()?))
            }
        };
        Some(Self {
            made_turn,
            due_turn,
            claim_en: claim.to_owned(),
            closed_turn,
        })
    }

    /// 还没结账、期限已到。
    pub fn is_due(&self, turn: u32) -> bool {
        self.closed_turn.is_none() && self.due_turn.is_some_and(|due| turn >= due)
    }

    /// 给 Jev 看的一行：期限状态由 Code 先比好。
    pub fn brief_en(&self, turn: u32) -> String {
        let status = match (self.closed_turn, self.due_turn) {
            (Some(closed), _) => format!("came due at turn {closed}"),
            (None, None) => "no deadline".to_owned(),
            (None, Some(due)) if turn >= due => "due now".to_owned(),
            (None, Some(due)) => format!("due in {} turn(s)", due - turn),
        };
        format!(
            "made at turn {} ({status}): {}",
            self.made_turn, self.claim_en
        )
    }
}

/// 承诺事件的英文事实。原话跟在后面：它经记忆裁剪进入核心记忆，供日后原样引用。
pub fn promise_fact_en(claim_en: &str, due_turn: Option<u32>, quote_zh: &str) -> String {
    let deadline = match due_turn {
        Some(due) => format!("{PROMISE_DUE}{due}"),
        None => String::new(),
    };
    format!("{PROMISE_MEMORY_MARK}{claim_en}{deadline}.{PROMISE_QUOTE_MARK}{quote_zh}{QUOTE_CLOSE}")
}

const PROMISE_MEMORY_MARK: &str = "The chief engineer publicly promised to ";
const PROMISE_QUOTE_MARK: &str = " Original words: “";
const QUOTE_CLOSE: char = '”';

/// 核心记忆里的一条承诺：哪一回合说的、何时到期、原话是什么。
#[derive(Debug, Clone, PartialEq)]
pub struct PromiseMemory {
    pub made_turn: u32,
    pub due_turn: Option<u32>,
    pub quote_zh: String,
}

impl PromiseMemory {
    /// 从一条核心记忆里读出承诺；这条记忆不是承诺时为 `None`。
    pub fn parse(memory: &str) -> Option<Self> {
        let (made_turn, fact) = split_memory_line(memory)?;
        let rest = fact.strip_prefix(PROMISE_MEMORY_MARK)?;
        let (claim, quote) = rest.split_once(PROMISE_QUOTE_MARK)?;
        let quote_zh = quote.strip_suffix(QUOTE_CLOSE)?.to_owned();
        let due_turn = claim
            .trim_end_matches('.')
            .rsplit_once(PROMISE_DUE)
            .and_then(|(_, due)| due.parse().ok());
        Some(Self {
            made_turn,
            due_turn,
            quote_zh,
        })
    }

    /// 在核心记忆里找某条账本承诺对应的原话。
    pub fn find(memories: &[String], promise: &PromiseRecord) -> Option<Self> {
        memories
            .iter()
            .filter_map(|memory| Self::parse(memory))
            .find(|memory| {
                memory.made_turn == promise.made_turn && memory.due_turn == promise.due_turn
            })
    }
}

/// 一条核心记忆（或事件事实）里给 Jev 看的部分：去掉承诺后面跟着的中文原话，Jev 只读英文。
pub fn without_quote(text: &str) -> &str {
    match text.split_once(PROMISE_QUOTE_MARK) {
        Some((head, _)) => head,
        None => text,
    }
}

/// 一条承诺原话给 LLM 看的样子：`T1: “原话”`。
pub fn quote_line(made_turn: u32, quote_zh: &str) -> String {
    format!("T{made_turn}: “{quote_zh}{QUOTE_CLOSE}")
}

/// 读回 [`quote_line`]：（立下承诺的回合, 原话）。
pub fn parse_quote_line(line: &str) -> Option<(u32, &str)> {
    let (turn, quote) = line.trim().strip_prefix('T')?.split_once(": “")?;
    Some((turn.parse().ok()?, quote.strip_suffix(QUOTE_CLOSE)?))
}

// ───────────────────────── 核心记忆 ─────────────────────────

/// 一个事件进入核心记忆后的样子：`T1: <英文事实>`。
pub fn memory_line(event: &WorldEvent) -> String {
    format!("T{}: {}", event.turn, event.fact_en)
}

/// 把核心记忆拆成（回合, 英文事实）；不是 `T<回合>: ` 开头的为 `None`。
pub fn split_memory_line(memory: &str) -> Option<(u32, &str)> {
    let (turn, fact) = memory.strip_prefix('T')?.split_once(": ")?;
    Some((turn.parse().ok()?, fact))
}

// ───────────────────────── 对赌条款 ─────────────────────────

/// 资本附加条件（Jev Choice）：ApexVC 同意宽限时开出的价码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapitalCondition {
    /// 压缩工期。
    CompressTimeline,
    /// 塞入商业菌株。
    CommercialStrain,
    /// 裁员。
    Layoffs,
}

impl CapitalCondition {
    pub const ALL: [Self; 3] = [
        Self::CompressTimeline,
        Self::CommercialStrain,
        Self::Layoffs,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::CompressTimeline => "compress_timeline",
            Self::CommercialStrain => "commercial_strain",
            Self::Layoffs => "layoffs",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|condition| condition.name() == name)
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::CompressTimeline => "压缩工期",
            Self::CommercialStrain => "塞入商业菌株",
            Self::Layoffs => "裁员",
        }
    }
}

/// ApexVC 的对赌条款。指标是“签署以来宜居指数的累计提升”：
/// 接口每年只给变化量，累计值是 Code 能自己加出来的。
///
/// 账本里的样子：
/// `ApexVC covenant signed at turn 1: habitability +8.0 by turn 4; progress -3.5; clawback 150 M$`，
/// 质询后再加 `; final notice (compress_timeline)`。
#[derive(Debug, Clone, PartialEq)]
pub struct CovenantTerms {
    pub signed_turn: u32,
    pub due_turn: u32,
    /// 要求的宜居指数累计提升。
    pub target: f64,
    /// 签署以来已完成的累计提升。
    pub progress: f64,
    /// 违约时追回的金额（百万美元）。
    pub clawback_musd: f64,
    /// 已经质询过一次、下了最后通牒：再到期不开会，直接扣款。
    pub final_notice: bool,
    /// 最后通牒附带的资本条件。
    pub condition: Option<CapitalCondition>,
}

/// 对赌进度相对工期的快慢。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CovenantPace {
    /// 已达标。
    Met,
    /// 跟得上工期。
    OnTrack,
    /// 落后于工期。
    Behind,
}

impl CovenantPace {
    pub fn name(self) -> &'static str {
        match self {
            Self::Met => "met",
            Self::OnTrack => "on_track",
            Self::Behind => "behind",
        }
    }
}

const COVENANT_PREFIX: &str = "ApexVC covenant signed at turn ";
const COVENANT_FINAL: &str = "; final notice";

impl CovenantTerms {
    pub fn render(&self) -> String {
        let mut line = format!(
            "{COVENANT_PREFIX}{}: habitability {} by turn {}; progress {}; clawback {:.0} M$",
            self.signed_turn,
            signed(self.target),
            self.due_turn,
            signed(self.progress),
            self.clawback_musd,
        );
        if self.final_notice {
            line.push_str(COVENANT_FINAL);
            if let Some(condition) = self.condition {
                line.push_str(&format!(" ({})", condition.name()));
            }
        }
        line
    }

    pub fn parse(line: &str) -> Option<Self> {
        let rest = line.strip_prefix(COVENANT_PREFIX)?;
        let (signed_turn, rest) = rest.split_once(": habitability ")?;
        let (target, rest) = rest.split_once(" by turn ")?;
        let (due_turn, rest) = rest.split_once("; progress ")?;
        let (progress, rest) = rest.split_once("; clawback ")?;
        let (clawback, rest) = rest.split_once(" M$")?;
        let (final_notice, condition) = match rest.strip_prefix(COVENANT_FINAL) {
            None if rest.is_empty() => (false, None),
            None => return None,
            Some("") => (true, None),
            Some(tail) => {
                let name = tail.strip_prefix(" (")?.strip_suffix(')')?;
                (true, Some(CapitalCondition::from_name(name)?))
            }
        };
        Some(Self {
            signed_turn: signed_turn.parse().ok()?,
            due_turn: due_turn.parse().ok()?,
            target: target.parse().ok()?,
            progress: progress.parse().ok()?,
            clawback_musd: clawback.parse().ok()?,
            final_notice,
            condition,
        })
    }

    pub fn is_met(&self) -> bool {
        self.progress >= self.target
    }

    pub fn is_due(&self, turn: u32) -> bool {
        turn >= self.due_turn
    }

    pub fn turns_left(&self, turn: u32) -> u32 {
        self.due_turn.saturating_sub(turn)
    }

    /// 进度相对工期的快慢：把目标按工期均摊，完成了应得份额的 `on_track_share` 就算跟得上。
    pub fn pace(&self, turn: u32, on_track_share: f64) -> CovenantPace {
        if self.is_met() {
            return CovenantPace::Met;
        }
        let window = self.due_turn.saturating_sub(self.signed_turn).max(1);
        let elapsed = turn.saturating_sub(self.signed_turn).min(window);
        let expected = self.target * f64::from(elapsed) / f64::from(window);
        if self.progress >= expected * on_track_share {
            CovenantPace::OnTrack
        } else {
            CovenantPace::Behind
        }
    }

    /// 给 Jev 看的一行。
    pub fn brief_en(&self, turn: u32, pace: CovenantPace) -> String {
        let deadline = if self.is_due(turn) {
            "deadline reached this turn".to_owned()
        } else {
            format!("{} turn(s) left", self.turns_left(turn))
        };
        let notice = if self.final_notice {
            "; already under final notice"
        } else {
            ""
        };
        format!(
            "ApexVC requires cumulative habitability {} by turn {}; progress so far {}; \
             {deadline}; pace {}; {:.0} M$ clawback at stake{notice}",
            signed(self.target),
            self.due_turn,
            signed(self.progress),
            pace.name(),
            self.clawback_musd,
        )
    }

    /// 给玩家看的中文条款。
    pub fn describe_zh(&self) -> String {
        let notice = match (self.final_notice, self.condition) {
            (false, _) => String::new(),
            (true, None) => "；最后通牒".to_owned(),
            (true, Some(condition)) => format!("；最后通牒，附加条件：{}", condition.name_zh()),
        };
        format!(
            "ApexVC 对赌（第 {} 回合签署）：第 {} 回合前宜居指数累计 {}，目前 {}；违约追回 {:.0} M$",
            self.signed_turn,
            self.due_turn,
            signed(self.target),
            signed(self.progress),
            self.clawback_musd,
        ) + &notice
    }
}

/// 带符号的一位小数；绝对值不到 0.05 的按 +0.0 写，免得出现 -0.0。
pub fn signed(value: f64) -> String {
    if value.abs() < 0.05 {
        "+0.0".to_owned()
    } else {
        format!("{value:+.1}")
    }
}
