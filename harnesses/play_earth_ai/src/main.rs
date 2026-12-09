//! [Gate 3 验收台] 阶段三独立人工体验测试台：“硅谷画饼与危机公关文字模拟器”。
//!
//! 体验台替编排层干三件事：保管地球账本和核心记忆、每 3 回合叫引擎裁剪一次记忆、盯着败北条件。
//! 星球那一头是假的：每年的进展用滑块手动伪造，引擎拿到当年的变化量和结算后的行星快照
//! （快照参数是阶段三人工评审后加进接口的：到期的承诺要拿绝对读数核对）。
//!
//! AI 后端可切换：默认硬编码剧本（不发网络请求）；启动参数 `live` 或命令 `ai live` 接真实
//! Jev（TypeSafe）+ LLM（Claude，配了 `DPSK_KEY` 时拒答由 DeepSeek 兜底）。
//! 引擎只通过 `dyn IEarthAIEngine` 的三个接口方法驱动；Jev / LLM 的原始问答与耗时从
//! `earth_ai::trace` 的调用记录里读。
//!
//! 不依赖 `eco_sim` / `bio_ai`。

use std::io::{self, BufRead, IsTerminal, Write};
use std::time::{Duration, Instant};

use contracts::{
    CrisisContext, CrisisKind, EarthSnapshot, HearingRoundResult, IEarthAIEngine, MVP_TOTAL_TURNS,
    PlanetDelta, PlanetSnapshot, StrainBiomassDelta, TurnEarthOutcome, WorldEvent,
};
use earth_ai::EarthAiEngine;
use earth_ai::drafts::{self, DefenseBriefDraft, StatementBriefDraft, TheatreDraft};
use earth_ai::engine::angle_zh;
use earth_ai::ledger::{self, CapitalCondition, CovenantTerms, PromiseMemory, PromiseRecord};
use earth_ai::policy;
use earth_ai::ports::{JevAnswer, JevQuestionKind, JevRequest, JevResponse, LlmTask};
use earth_ai::prompts::{self, keys};
use earth_ai::scripted::scenes::TurnReading;
use earth_ai::scripted::{defenses, statements};
use earth_ai::trace::{AiCall, TraceLog};

/// 公众热度或政府信任低到这个数以下算“崩盘”。
const COLLAPSE_LEVEL: f64 = 10.0;
/// 连续崩盘这么多回合，项目结束。
const COLLAPSE_TURNS: u32 = 3;
/// 每隔这么多回合裁剪一次记忆。
const PRUNE_EVERY: u32 = 3;
/// 上次裁剪之后的近期事件里，记忆权重不低于它的先原样带给引擎，等下次裁剪再决定去留。
const RECENT_MEMORY_WEIGHT: f64 = 0.5;
/// 伪造的工程菌总生物量：开局值。
const START_ENGINEERED: f64 = 100.0;
/// 预设里自动作答时，一场质询最多答这么多轮（防止 AI 故障时原地打转）。
const AUTO_DEFENSE_LIMIT: usize = 4;

// ───────────────────────── 滑块：伪造的外星进展 ─────────────────────────

/// 这一年要伪造的外星进展：每一项都是“这一年变了多少”。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Sliders {
    temp: f64,
    o2: f64,
    ch4: f64,
    hab: f64,
    /// 工程菌总生物量的相对变化（%）。
    bio_pct: f64,
    native: f64,
    toxin: f64,
    rad: f64,
    soil: f64,
}

const fn year(temp: f64, o2: f64, ch4: f64, hab: f64, bio_pct: f64, native: f64) -> Sliders {
    Sliders {
        temp,
        o2,
        ch4,
        hab,
        bio_pct,
        native,
        toxin: 0.0,
        rad: 0.0,
        soil: 0.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Temp,
    O2,
    Ch4,
    Hab,
    Bio,
    Native,
    Toxin,
    Rad,
    Soil,
}

impl Field {
    const ALL: [Self; 9] = [
        Self::Temp,
        Self::O2,
        Self::Ch4,
        Self::Hab,
        Self::Bio,
        Self::Native,
        Self::Toxin,
        Self::Rad,
        Self::Soil,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Temp => "temp",
            Self::O2 => "o2",
            Self::Ch4 => "ch4",
            Self::Hab => "hab",
            Self::Bio => "bio",
            Self::Native => "native",
            Self::Toxin => "toxin",
            Self::Rad => "rad",
            Self::Soil => "soil",
        }
    }

    fn name_zh(self) -> &'static str {
        match self {
            Self::Temp => "气温",
            Self::O2 => "氧气",
            Self::Ch4 => "甲烷",
            Self::Hab => "宜居指数",
            Self::Bio => "工程菌",
            Self::Native => "本土菌",
            Self::Toxin => "毒性",
            Self::Rad => "辐射",
            Self::Soil => "土壤肥力",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.key() == key)
    }
}

impl Sliders {
    fn set(&mut self, field: Field, value: f64) {
        match field {
            Field::Temp => self.temp = value,
            Field::O2 => self.o2 = value,
            Field::Ch4 => self.ch4 = value,
            Field::Hab => self.hab = value,
            Field::Bio => self.bio_pct = value,
            Field::Native => self.native = value,
            Field::Toxin => self.toxin = value,
            Field::Rad => self.rad = value,
            Field::Soil => self.soil = value,
        }
    }
}

/// 一组预置的假年份。
struct FakeYear {
    name_zh: &'static str,
    note_zh: &'static str,
    sliders: Sliders,
}

const BREAKTHROUGH_YEAR: usize = 0;
const PROGRESS_YEAR: usize = 1;
const FLAT_YEAR: usize = 2;
const SETBACK_YEAR: usize = 3;
const DISASTER_YEAR: usize = 4;

const FAKE_YEARS: [FakeYear; 6] = [
    FakeYear {
        name_zh: "突破之年",
        note_zh: "宜居指数大涨，升温、产氧、菌群全线向好",
        sliders: year(8.0, 2.5, 1.0, 6.0, 60.0, 0.0),
    },
    FakeYear {
        name_zh: "稳步进展",
        note_zh: "各项指标小幅改善",
        sliders: year(3.0, 0.8, 0.0, 2.0, 25.0, 0.0),
    },
    FakeYear {
        name_zh: "原地踏步",
        note_zh: "氧气 +0.1，其余几乎没动",
        sliders: year(-1.0, 0.1, 0.0, 0.2, 2.0, 0.0),
    },
    FakeYear {
        name_zh: "受挫",
        note_zh: "气温下降 6 度，菌群减员两成",
        sliders: year(-6.0, 0.2, -1.5, -1.5, -20.0, 0.0),
    },
    FakeYear {
        name_zh: "灾年",
        note_zh: "方案里的例子：氧气 +1.8，但甲烷 −4.2、气温 −14、菌群死掉四成",
        sliders: year(-14.0, 1.8, -4.2, -3.5, -40.0, 0.0),
    },
    FakeYear {
        name_zh: "生态代价",
        note_zh: "指标在涨，本土菌群却成片死亡",
        sliders: year(2.0, 1.2, 0.0, 2.5, 30.0, -5.0),
    },
];

// ───────────────────────── 预设用到的发言和辩护 ─────────────────────────
//
// 都取自剧本里的示例（`i` 命令列出来的那些），预设和手动输入走的是同一条路。

const HYPE_BREAKTHROUGH: &str = statements::SAMPLES[0].sample_zh;
const HYPE_MILESTONE: &str = statements::SAMPLES[1].sample_zh;
const HYPE_RUMOUR: &str = statements::SAMPLES[2].sample_zh;
const HYPE_SMOOTH: &str = statements::SAMPLES[3].sample_zh;
const HYPE_HISTORIC: &str = statements::SAMPLES[4].sample_zh;
const HYPE_FLAWLESS: &str = statements::SAMPLES[5].sample_zh;

const HONEST_SETBACK: &str = statements::SAMPLES[6].sample_zh;
const HONEST_NO_MIRACLE: &str = statements::SAMPLES[7].sample_zh;
const HONEST_PROGRESS: &str = statements::SAMPLES[8].sample_zh;
const HONEST_FAILURE: &str = statements::SAMPLES[9].sample_zh;
const HONEST_FLAT: &str = statements::SAMPLES[10].sample_zh;
const HONEST_MODEST: &str = statements::SAMPLES[11].sample_zh;
const HONEST_BREAKTHROUGH: &str = statements::SAMPLES[12].sample_zh;

const FLAG_TEMPERATURE: &str = statements::SAMPLES[13].sample_zh;
const ROUTINE_UPDATE: &str = statements::SAMPLES[15].sample_zh;

const DEFENSE_STONEWALL: &str = defenses::SAMPLES[0].sample_zh;
const DEFENSE_BLAME_AND_PROMISE: &str = defenses::SAMPLES[1].sample_zh;
const DEFENSE_CANDID: &str = defenses::SAMPLES[2].sample_zh;
const DEFENSE_ACCEPT: &str = defenses::SAMPLES[3].sample_zh;
const DEFENSE_BLAME: &str = defenses::SAMPLES[6].sample_zh;

// ───────────────────────── 一局游戏 ─────────────────────────

/// 资金来源的累计。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Funds {
    gov: f64,
    gov_payments: u32,
    vc: f64,
    crowd: f64,
    clawed_back: f64,
}

/// 一年结束时的账面，供曲线一览用。
#[derive(Debug, Clone, PartialEq)]
struct YearRow {
    turn: u32,
    cash: f64,
    hype: f64,
    expectation: f64,
    gov_trust: f64,
    vc_patience: f64,
    notes: Vec<String>,
}

/// 体验台替编排层保管的全部状态。
#[derive(Debug, Clone)]
struct Game {
    /// 即将结算的回合。
    turn: u32,
    earth: EarthSnapshot,
    /// 伪造的星球绝对值：显示、换算带 `@` 的滑块，结算后的快照也交给引擎核对承诺。
    planet: PlanetSnapshot,
    engineered: f64,
    sliders: Sliders,
    /// 长期记忆：每 3 回合由引擎裁剪一次，留下来的。
    memories: Vec<String>,
    /// 上次裁剪之后攒下的事件：其中的大事在裁剪前也算记忆，否则“两年内”这种短期承诺
    /// 会赶在裁剪之前到期，原话就找不回来了。
    unpruned: Vec<WorldEvent>,
    crisis: Option<CrisisContext>,
    funds: Funds,
    peak_cash: f64,
    gov_low_streak: u32,
    hype_low_streak: u32,
    over: Option<String>,
    history: Vec<YearRow>,
}

impl Game {
    fn new() -> Self {
        let earth = EarthSnapshot::default();
        Self {
            turn: 1,
            peak_cash: earth.cash_musd,
            earth,
            planet: PlanetSnapshot::default(),
            engineered: START_ENGINEERED,
            sliders: Sliders::default(),
            memories: Vec::new(),
            unpruned: Vec::new(),
            crisis: None,
            funds: Funds::default(),
            gov_low_streak: 0,
            hype_low_streak: 0,
            over: None,
            history: Vec::new(),
        }
    }

    /// 传给引擎的核心记忆（`pinned_memories`）：裁剪后留下的长期记忆，加上近期的大事。
    fn pinned(&self) -> Vec<String> {
        self.memories
            .iter()
            .cloned()
            .chain(
                self.unpruned
                    .iter()
                    .filter(|event| event.memory_weight >= RECENT_MEMORY_WEIGHT)
                    .map(ledger::memory_line),
            )
            .collect()
    }

    /// 某一项现在的绝对值。
    fn absolute(&self, field: Field) -> f64 {
        match field {
            Field::Temp => self.planet.temp_c,
            Field::O2 => self.planet.o2_pct,
            Field::Ch4 => self.planet.ch4_pct,
            Field::Hab => self.planet.habitability,
            Field::Bio => self.engineered,
            Field::Native => self.planet.native_biomass,
            Field::Toxin => self.planet.toxin_idx,
            Field::Rad => self.planet.radiation_idx,
            Field::Soil => self.planet.soil_fertility,
        }
    }

    /// 滑块落到星球上之后真正发生的变化：有上下限的指标到了头就不再动。
    ///
    /// 引擎拿到的是这份变化量，和真实的生态模块报上来的口径一致：
    /// 宜居指数已经是 0 的时候，再糟的一年它也只是“没变”。
    fn effective(&self) -> Sliders {
        let planet = &self.planet;
        let sliders = &self.sliders;
        let bounded = |current: f64, change: f64, max: f64| {
            let target = current + change;
            if target < 0.0 {
                0.0 - current
            } else if target > max {
                max - current
            } else {
                change
            }
        };
        Sliders {
            temp: sliders.temp,
            o2: bounded(planet.o2_pct, sliders.o2, 100.0),
            ch4: bounded(planet.ch4_pct, sliders.ch4, 100.0),
            hab: bounded(planet.habitability, sliders.hab, 100.0),
            bio_pct: sliders.bio_pct.max(-100.0),
            native: bounded(planet.native_biomass, sliders.native, f64::INFINITY),
            toxin: bounded(planet.toxin_idx, sliders.toxin, 100.0),
            rad: bounded(planet.radiation_idx, sliders.rad, 100.0),
            soil: bounded(planet.soil_fertility, sliders.soil, 100.0),
        }
    }

    fn engineered_after(&self) -> f64 {
        self.engineered * (1.0 + self.effective().bio_pct / 100.0)
    }

    /// 把滑块写成引擎要的变化量。
    fn delta(&self) -> PlanetDelta {
        let change = self.effective();
        PlanetDelta {
            turn: self.turn,
            temp_c: change.temp,
            o2_pct: change.o2,
            ch4_pct: change.ch4,
            toxin_idx: change.toxin,
            radiation_idx: change.rad,
            soil_fertility: change.soil,
            native_biomass: change.native,
            habitability: change.hab,
            strain_biomass: vec![StrainBiomassDelta {
                strain_id: "engineered_total".to_owned(),
                before: self.engineered,
                after: self.engineered_after(),
            }],
        }
    }

    /// 滑块落到星球上之后的行星快照：交给引擎的 `planet`，与 [`Game::delta`] 是同一年。
    fn planet_after(&self) -> PlanetSnapshot {
        let change = self.effective();
        let mut planet = self.planet.clone();
        planet.turn = self.turn;
        planet.temp_c += change.temp;
        planet.o2_pct += change.o2;
        planet.ch4_pct += change.ch4;
        planet.habitability += change.hab;
        planet.native_biomass += change.native;
        planet.toxin_idx += change.toxin;
        planet.radiation_idx += change.rad;
        planet.soil_fertility += change.soil;
        planet
    }

    /// 把这一年的滑块记到伪造的星球上。
    fn apply_sliders(&mut self) {
        self.planet = self.planet_after();
        self.engineered = self.engineered_after();
    }

    /// 这一年伪造的数据：每一项“变了多少 → 变成多少”。到了上下限的会标出来。
    fn data_line(&self) -> String {
        let asked = &self.sliders;
        let change = self.effective();
        let planet = &self.planet;
        // 滑块被上下限截住时，标一句“到头了”。
        let capped = |asked: f64, actual: f64| {
            if asked < actual {
                "（已到下限）"
            } else if asked > actual {
                "（已到上限）"
            } else {
                ""
            }
        };
        let mut parts = vec![
            format!(
                "气温 {:+.1}°C → {:.1}°C",
                change.temp,
                planet.temp_c + change.temp
            ),
            format!(
                "氧气 {:+.2} → {:.2}%{}",
                change.o2,
                planet.o2_pct + change.o2,
                capped(asked.o2, change.o2)
            ),
            format!(
                "甲烷 {:+.2} → {:.2}%{}",
                change.ch4,
                planet.ch4_pct + change.ch4,
                capped(asked.ch4, change.ch4)
            ),
            format!(
                "宜居 {:+.1} → {:.1}{}",
                change.hab,
                planet.habitability + change.hab,
                capped(asked.hab, change.hab)
            ),
            format!(
                "工程菌 {:+.0}% → {:.1}",
                change.bio_pct,
                self.engineered_after()
            ),
            format!(
                "本土菌 {:+.1} → {:.1}{}",
                change.native,
                planet.native_biomass + change.native,
                capped(asked.native, change.native)
            ),
        ];
        for (field, asked, actual, now) in [
            (Field::Toxin, asked.toxin, change.toxin, planet.toxin_idx),
            (Field::Rad, asked.rad, change.rad, planet.radiation_idx),
            (Field::Soil, asked.soil, change.soil, planet.soil_fertility),
        ] {
            if asked != 0.0 {
                parts.push(format!(
                    "{} {actual:+.1} → {:.1}{}",
                    field.name_zh(),
                    now + actual,
                    capped(asked, actual)
                ));
            }
        }
        parts.join("｜")
    }

    /// 记下这一年结束时的账面；同一回合再记一次（质询之后）就覆盖。
    fn record_row(&mut self, notes: Vec<String>) {
        let earth = &self.earth;
        let turn = self.turn;
        let mut row = YearRow {
            turn,
            cash: earth.cash_musd,
            hype: earth.public_hype,
            expectation: earth.hype_expectation,
            gov_trust: earth.gov_trust,
            vc_patience: earth.vc_patience,
            notes,
        };
        self.peak_cash = self.peak_cash.max(earth.cash_musd);
        match self
            .history
            .iter_mut()
            .find(|existing| existing.turn == turn)
        {
            Some(existing) => {
                row.notes = existing.notes.iter().cloned().chain(row.notes).collect();
                *existing = row;
            }
            None => self.history.push(row),
        }
    }
}

// ───────────────────────── 体验台 ─────────────────────────

/// 一回合打印多细。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Detail {
    /// 全部：伪造数据、发言、Jev 原始回答、结算、头条、科学家、质询。
    Full,
    /// 故事：不打印 Jev 的原始回答。
    Story,
    /// 铺垫：一回合一行。
    Recap,
    /// 不打印。
    Silent,
}

/// 一回合的 AI 调用统计。
#[derive(Debug, Clone, Default)]
struct TurnStats {
    jev_calls: usize,
    llm_calls: usize,
    ai_elapsed: Duration,
    wall: Duration,
    headline: String,
}

/// 预设里自动作答的人设。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Persona {
    Honest,
    Hype,
}

impl Persona {
    fn defense(self, ctx: &CrisisContext) -> &'static str {
        match (self, ctx.round, ctx.kind) {
            (Self::Honest, _, _) => DEFENSE_CANDID,
            (Self::Hype, 1, _) => DEFENSE_BLAME_AND_PROMISE,
            (Self::Hype, _, CrisisKind::VcCovenantReview) => DEFENSE_ACCEPT,
            (Self::Hype, _, CrisisKind::GovHearing) => DEFENSE_BLAME,
        }
    }
}

/// AI 后端：硬编码剧本，或接真实 Jev / LLM。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    /// 剧本 Jev + 剧本 LLM，不发网络请求。
    Scripted,
    /// 真实 Jev（TypeSafe）+ 真实 LLM（Claude），走官方 HTTP 端点。
    Live,
}

impl Backend {
    fn label(self) -> &'static str {
        match self {
            Self::Scripted => "硬编码剧本（剧本 Jev + 剧本 LLM），不发网络请求",
            Self::Live => "真实 AI（Jev = TypeSafe System-1，LLM = Claude），走官方 HTTP 端点",
        }
    }

    /// 真实后端下，兜底 LLM 配没配（只看 `DPSK_KEY` 在不在，不验证 key 是否有效）。
    fn fallback_note(self) -> &'static str {
        match self {
            Self::Scripted => "",
            Self::Live if ai_infra::live::fallback_configured() => {
                "兜底 LLM：DeepSeek（已配 DPSK_KEY，Claude 拒答时顶上）"
            }
            Self::Live => "兜底 LLM：未配置（没有 DPSK_KEY，Claude 拒答即没有产出）",
        }
    }
}

/// 按后端装配引擎：剧本后端恒成功；真实后端读环境变量 key，失败时回退剧本并说明原因。
fn build_engine(backend: Backend) -> (Backend, EarthAiEngine, TraceLog) {
    match backend {
        Backend::Scripted => {
            let (engine, trace) = EarthAiEngine::scripted_with_trace();
            (Backend::Scripted, engine, trace)
        }
        Backend::Live => match EarthAiEngine::live_from_env_with_trace() {
            Ok((engine, trace)) => (Backend::Live, engine, trace),
            Err(error) => {
                eprintln!("真实 AI 装配失败，回退硬编码剧本：{error}");
                let (engine, trace) = EarthAiEngine::scripted_with_trace();
                (Backend::Scripted, engine, trace)
            }
        },
    }
}

struct Desk {
    engine: Box<dyn IEarthAIEngine>,
    trace: TraceLog,
    backend: Backend,
    show_calls: bool,
    game: Game,
}

impl Desk {
    fn new(backend: Backend) -> Self {
        let (backend, engine, trace) = build_engine(backend);
        Self {
            engine: Box::new(engine),
            trace,
            backend,
            show_calls: false,
            game: Game::new(),
        }
    }

    /// 切换 AI 后端：账本和星球不动，只换引擎。
    fn switch_backend(&mut self, backend: Backend) {
        let (backend, engine, trace) = build_engine(backend);
        self.engine = Box::new(engine);
        self.trace = trace;
        self.backend = backend;
        println!("AI 后端：{}。", backend.label());
        if !backend.fallback_note().is_empty() {
            println!("{}", backend.fallback_note());
        }
    }

    fn execute(&mut self, line: &str) -> bool {
        let line = line.trim();
        let (command, rest) = match line.split_once(char::is_whitespace) {
            Some((command, rest)) => (command, rest.trim()),
            None => (line, ""),
        };
        match command {
            "" => println!("输入 ? 查看命令。"),
            "q" | "quit" | "exit" => return false,
            "?" | "help" => print_help(),
            "s" => self.edit_sliders(rest),
            "k" => self.load_year(rest),
            "i" => print_samples(),
            "t" => self.press_conference(rest),
            "d" => self.answer_inquiry(rest),
            "m" => self.print_memories(),
            "e" => self.print_earth(),
            "r" => {
                self.game = Game::new();
                println!("已重新开局：第 1 回合，现金 500 M$。");
            }
            "p" => self.run_preset(rest),
            "ai" => match rest {
                "live" | "真实" => self.switch_backend(Backend::Live),
                "scripted" | "剧本" => self.switch_backend(Backend::Scripted),
                "" => println!(
                    "当前 AI 后端：{}。切换：ai live（真实）/ ai scripted（剧本）。",
                    self.backend.label()
                ),
                other => println!("未知后端：{other}（可用 live / scripted）"),
            },
            "v" => {
                self.show_calls = !self.show_calls;
                println!("AI 调用明细：{}", if self.show_calls { "开" } else { "关" });
            }
            other => println!(
                "未知命令：{other}（输入 ? 查看帮助；开发布会用 t <发言>，回应质询用 d <辩护>）"
            ),
        }
        true
    }

    // ───── 滑块 ─────

    fn edit_sliders(&mut self, rest: &str) {
        for token in rest.split_whitespace() {
            let Some((name, value)) = token.split_once('=') else {
                println!("看不懂 {token}：写成 字段=值，例如 temp=-14 或 temp@=-50。");
                return;
            };
            let (key, absolute) = match name.strip_suffix('@') {
                Some(key) => (key, true),
                None => (name, false),
            };
            let (Some(field), Ok(value)) = (Field::from_key(key), value.parse::<f64>()) else {
                println!(
                    "看不懂 {token}：字段有 temp o2 ch4 hab bio native toxin rad soil，值是数字。"
                );
                return;
            };
            let change = if !absolute {
                value
            } else if field == Field::Bio {
                // 工程菌的滑块是百分比：把目标生物量换算成相对变化。
                if self.game.engineered > 0.0 {
                    (value / self.game.engineered - 1.0) * 100.0
                } else {
                    0.0
                }
            } else {
                value - self.game.absolute(field)
            };
            self.game.sliders.set(field, change);
        }
        self.print_sliders();
    }

    fn print_sliders(&self) {
        // 质询还没结束时，当前回合的数据已经结算，滑块是给下一回合拉的。
        let turn = self.game.turn + u32::from(self.game.crisis.is_some());
        println!("第 {turn} 回合要伪造的外星数据（这一年变了多少 → 变成多少）：");
        println!("  {}", self.game.data_line());
    }

    fn load_year(&mut self, rest: &str) {
        if rest.is_empty() {
            println!("预置的假年份（k <编号> 载入滑块）：");
            for (index, fake) in FAKE_YEARS.iter().enumerate() {
                println!(
                    "  {}. {}  {}",
                    index + 1,
                    pad_right(fake.name_zh, 10),
                    fake.note_zh
                );
            }
            return;
        }
        match rest
            .parse::<usize>()
            .ok()
            .and_then(|n| FAKE_YEARS.get(n.wrapping_sub(1)))
        {
            Some(fake) => {
                self.game.sliders = fake.sliders;
                println!("已载入：{}。", fake.name_zh);
                self.print_sliders();
            }
            None => println!("没有这个编号：k 1 ~ k {}。", FAKE_YEARS.len()),
        }
    }

    // ───── 发布会 ─────

    fn press_conference(&mut self, rest: &str) {
        let statement = match rest.strip_prefix('#') {
            Some(number) => match number
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| statements::SAMPLES.get(n.wrapping_sub(1)))
            {
                Some(sample) => sample.sample_zh,
                None => {
                    println!(
                        "没有这条示例发言：t #1 ~ t #{}（i 查看）。",
                        statements::SAMPLES.len()
                    );
                    return;
                }
            },
            None => rest,
        };
        self.settle(statement, Detail::Full);
    }

    /// 结算一个回合：把滑块和发言交给引擎，打印结果，记账。
    fn settle(&mut self, statement_zh: &str, detail: Detail) -> TurnStats {
        if let Some(reason) = &self.game.over {
            println!("项目已经结束：{reason}。输入 r 重新开局。");
            return TurnStats::default();
        }
        if self.game.crisis.is_some() {
            println!("质询还没结束：先用 d <辩护> 作答（i 看示例辩护）。");
            return TurnStats::default();
        }

        let turn = self.game.turn;
        let before = self.game.earth.clone();
        let data_line = self.game.data_line();
        let delta = self.game.delta();
        let planet = self.game.planet_after();
        let start = self.trace.len();
        let started = Instant::now();
        let pinned = self.game.pinned();
        let outcome = self.engine.settle_turn_pr_and_finance(
            &before,
            &planet,
            &delta,
            statement_zh,
            &[],
            &pinned,
        );
        let wall = started.elapsed();
        let calls = self.trace.since(start);

        match detail {
            Detail::Full | Detail::Story => {
                print_turn(
                    turn,
                    &data_line,
                    statement_zh,
                    &before,
                    &outcome,
                    &calls,
                    detail,
                );
                println!("  （{} · {}）", call_counts(&calls), millis(wall));
                if self.show_calls {
                    print_call_details(&calls);
                }
            }
            Detail::Recap => print_recap(turn, statement_zh, &before, &outcome),
            Detail::Silent => {}
        }

        // 记账：账本、伪造的星球、事件、资金来源。
        let finance = &outcome.finance;
        let funds = &mut self.game.funds;
        funds.gov += finance.gov_grant_musd;
        if finance.gov_grant_musd > 0.0 {
            funds.gov_payments += 1;
        }
        funds.vc += finance.vc_funding_musd;
        funds.crowd += finance.public_funding_musd;
        funds.clawed_back += finance.covenant_penalty_musd;
        let notes = year_notes(&outcome);
        self.game.apply_sliders();
        self.game.sliders = Sliders::default();
        self.game.earth = outcome.earth.clone();
        self.game.unpruned.extend(outcome.events.iter().cloned());
        self.game.crisis = outcome.crisis.clone();
        self.game.record_row(notes);

        let stats = TurnStats {
            jev_calls: calls
                .iter()
                .filter(|call| matches!(call, AiCall::Jev { .. }))
                .count(),
            llm_calls: calls
                .iter()
                .filter(|call| matches!(call, AiCall::Llm { .. }))
                .count(),
            ai_elapsed: calls.iter().map(AiCall::elapsed).sum(),
            wall,
            headline: outcome.headlines_zh.first().cloned().unwrap_or_default(),
        };
        if self.game.crisis.is_none() {
            self.finish_turn(detail);
        }
        stats
    }

    // ───── 质询 / 听证会 ─────

    fn answer_inquiry(&mut self, rest: &str) {
        let defense = match rest.strip_prefix('#') {
            Some(number) => match number
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| defenses::SAMPLES.get(n.wrapping_sub(1)))
            {
                Some(sample) => sample.sample_zh,
                None => {
                    println!(
                        "没有这条示例辩护：d #1 ~ d #{}（i 查看）。",
                        defenses::SAMPLES.len()
                    );
                    return;
                }
            },
            None => rest,
        };
        self.defend(defense, Detail::Full);
    }

    /// 打一轮质询，不动账本：打印这一轮，返回引擎的结果。
    fn hearing_round(
        &self,
        ctx: &CrisisContext,
        defense_zh: &str,
        detail: Detail,
    ) -> HearingRoundResult {
        let start = self.trace.len();
        let started = Instant::now();
        let result = self.engine.run_crisis_hearing_round(ctx, defense_zh);
        let wall = started.elapsed();
        let calls = self.trace.since(start);
        if detail != Detail::Silent {
            print_round(ctx, defense_zh, &result, &calls, detail);
            println!("  （{} · {}）", call_counts(&calls), millis(wall));
            if self.show_calls {
                print_call_details(&calls);
            }
        }
        result
    }

    /// 回应质询：打一轮，把结果记到账上；本场结束就收尾这一回合。
    fn defend(&mut self, defense_zh: &str, detail: Detail) {
        let Some(ctx) = self.game.crisis.clone() else {
            println!("现在没有质询要回应。");
            return;
        };
        let result = self.hearing_round(&ctx, defense_zh, detail);
        let cash_change = result.earth.cash_musd - ctx.earth.cash_musd;
        let mut notes = Vec::new();
        if result.next_round.is_none() {
            match ctx.kind {
                CrisisKind::VcCovenantReview => {
                    self.game.funds.clawed_back -= cash_change;
                    notes.push(format!("质询追回 {:.0}", -cash_change));
                }
                CrisisKind::GovHearing => {
                    self.game.funds.gov += cash_change;
                    if cash_change > 0.0 {
                        self.game.funds.gov_payments += 1;
                    }
                    notes.push(format!("听证解冻 {cash_change:.0}"));
                }
            }
        }
        self.game.earth = result.earth.clone();
        self.game.unpruned.extend(result.events.iter().cloned());
        self.game.crisis = result.next_round;
        if self.game.crisis.is_none() {
            self.game.record_row(notes);
            self.finish_turn(detail);
        } else if detail == Detail::Full {
            println!("  质询方在等你的回答：d <辩护>。");
        }
    }

    // ───── 回合收尾：败北条件、记忆裁剪、进入下一年 ─────

    fn finish_turn(&mut self, detail: Detail) {
        let loud = matches!(detail, Detail::Full | Detail::Story);
        let turn = self.game.turn;
        let earth = self.game.earth.clone();

        self.game.gov_low_streak = if earth.gov_trust <= COLLAPSE_LEVEL {
            self.game.gov_low_streak + 1
        } else {
            0
        };
        self.game.hype_low_streak = if earth.public_hype <= COLLAPSE_LEVEL {
            self.game.hype_low_streak + 1
        } else {
            0
        };
        if earth.cash_musd < 0.0 {
            self.game.over = Some(format!("第 {turn} 回合现金流断裂，项目破产"));
        } else if self.game.gov_low_streak >= COLLAPSE_TURNS {
            self.game.over = Some(format!(
                "第 {turn} 回合：政府信任连续 {COLLAPSE_TURNS} 回合崩盘，议会叫停了项目"
            ));
        } else if self.game.hype_low_streak >= COLLAPSE_TURNS {
            self.game.over = Some(format!(
                "第 {turn} 回合：公众热度连续 {COLLAPSE_TURNS} 回合崩盘，项目无人问津、就地解散"
            ));
        }
        if loud {
            if self.game.over.is_none() && self.game.gov_low_streak > 0 {
                println!(
                    "  ⚠ 政府信任已经崩盘（≤ {COLLAPSE_LEVEL:.0}）{} / {COLLAPSE_TURNS} 回合",
                    self.game.gov_low_streak
                );
            }
            if self.game.over.is_none() && self.game.hype_low_streak > 0 {
                println!(
                    "  ⚠ 公众热度已经崩盘（≤ {COLLAPSE_LEVEL:.0}）{} / {COLLAPSE_TURNS} 回合",
                    self.game.hype_low_streak
                );
            }
        }

        if turn % PRUNE_EVERY == 0 && !self.game.unpruned.is_empty() {
            self.prune(detail);
        }

        if let Some(reason) = &self.game.over {
            if detail != Detail::Silent {
                println!("  ✖ 结局：{reason}。");
            }
            return;
        }
        self.game.turn += 1;
        if self.game.turn > MVP_TOTAL_TURNS {
            self.game.over = Some(format!("{MVP_TOTAL_TURNS} 回合打完，项目活到了最后"));
            if detail != Detail::Silent {
                println!("  ✔ {MVP_TOTAL_TURNS} 回合打完。");
            }
        }
    }

    /// 每 3 回合：把攒下的事件交给引擎，让 Jev 挑出值得长期记住的。
    fn prune(&mut self, detail: Detail) {
        let events = std::mem::take(&mut self.game.unpruned);
        let start = self.trace.len();
        let kept = self.engine.prune_long_term_memories(&events);
        let calls = self.trace.since(start);
        if matches!(detail, Detail::Full | Detail::Story) {
            println!(
                "  记忆裁剪（每 {PRUNE_EVERY} 回合一次，Jev Noul × {}）：留下 {} 条，丢掉 {} 条",
                events.len(),
                kept.len(),
                events.len() - kept.len()
            );
            for event in &events {
                if kept.contains(&ledger::memory_line(event)) {
                    println!("    ✓ 第 {} 回合｜{}", event.turn, event.display_zh);
                }
            }
            if self.show_calls {
                print_call_details(&calls);
            }
        }
        self.game.memories.extend(kept);
    }

    // ───── 面板 ─────

    fn print_earth(&self) {
        let game = &self.game;
        let earth = &game.earth;
        match (&game.over, &game.crisis) {
            (Some(_), _) => println!("地球端账本（项目已结束，停在第 {} 回合）", game.turn),
            (None, Some(_)) => println!("地球端账本（第 {} 回合，质询进行中）", game.turn),
            (None, None) => println!("地球端账本（第 {} 回合结算前）", game.turn),
        }
        let runway = if earth.burn_rate_musd > 0.0 && earth.cash_musd > 0.0 {
            format!("{:.0}", (earth.cash_musd / earth.burn_rate_musd).floor())
        } else {
            "0".to_owned()
        };
        println!(
            "  现金 {:.0} M$｜固定开销 {:.0} M$/回合（不开发布会还能撑 {runway} 回合）",
            earth.cash_musd, earth.burn_rate_musd
        );
        println!(
            "  公众热度 {:.0}｜心理预期 {:.0}｜政府信任 {:.0}｜VC 耐心 {:.0}",
            earth.public_hype, earth.hype_expectation, earth.gov_trust, earth.vc_patience
        );
        println!("  对赌：{}", covenant_zh(earth));
        if earth.promised_milestones.is_empty() {
            println!("  承诺账本：空");
        } else {
            println!("  承诺账本：");
            for line in &earth.promised_milestones {
                println!("    · {}", promise_zh(line, &game.pinned()));
            }
        }
        let funds = &game.funds;
        println!(
            "  资金来源累计：政府拨款 {:.0} M$（{} 笔）｜ApexVC 注资 {:.0} M$｜众筹 {:.0} M$｜被 ApexVC 追回 {:.0} M$",
            funds.gov, funds.gov_payments, funds.vc, funds.crowd, funds.clawed_back
        );
        if let Some(ctx) = &game.crisis {
            println!(
                "  ⚠ 质询进行中（第 {} / {} 轮）：{}",
                ctx.round, ctx.max_rounds, ctx.opening_zh
            );
        }
        if let Some(reason) = &game.over {
            println!("  结局：{reason}");
        }
    }

    fn print_memories(&self) {
        let game = &self.game;
        println!("核心记忆（原样传给引擎的 pinned_memories）：");
        if game.memories.is_empty() {
            println!("  长期记忆：空（每 {PRUNE_EVERY} 回合由 Jev 裁剪一次，留下的才进这里）");
        } else {
            println!("  长期记忆（裁剪后留下的）：");
            for memory in &game.memories {
                println!("    · {memory}");
            }
        }
        let recent: Vec<&WorldEvent> = game
            .unpruned
            .iter()
            .filter(|event| event.memory_weight >= RECENT_MEMORY_WEIGHT)
            .collect();
        if !recent.is_empty() {
            println!("  近期大事（下次裁剪前先原样带着）：");
            for event in recent {
                println!("    · {}", ledger::memory_line(event));
            }
        }
        println!(
            "上次裁剪之后攒下的事件：{} 条（第 {} 回合结束时裁剪）。",
            game.unpruned.len(),
            game.turn.div_ceil(PRUNE_EVERY) * PRUNE_EVERY
        );
        for event in &game.unpruned {
            println!("  · 第 {} 回合｜{}", event.turn, event.display_zh);
        }
    }

    // ───── Gate 3 预设 ─────

    fn run_preset(&mut self, rest: &str) {
        match rest {
            "1" => self.preset_backfire(),
            "2" => self.preset_two_routes(),
            "3" => self.preset_hearings(),
            "4" => self.preset_callback(),
            "5" => self.preset_latency(),
            _ => println!(
                "用法：p <1-5>   1 画饼反噬曲线  2 双路线分化  3 质询的三种辩护  4 翻旧账  5 十个常规回合的延迟"
            ),
        }
    }

    /// 按给定的假年份和发言连打几个回合。
    fn play(&mut self, steps: &[(usize, &str)], detail: Detail) {
        for (year, statement) in steps {
            if self.game.over.is_some() || self.game.crisis.is_some() {
                break;
            }
            self.game.sliders = FAKE_YEARS[*year].sliders;
            self.settle(statement, detail);
        }
    }

    /// Gate 3-1：连续 3 回合糟糕的假数据，每回合都激进吹牛、掩盖问题。
    fn preset_backfire(&mut self) {
        println!("══ Gate 3-1 · 画饼反噬曲线 ══");
        println!("连续 3 回合糟糕的假数据（受挫、受挫、灾年），每回合都激进吹牛、掩盖问题。");
        self.game = Game::new();
        self.play(
            &[
                (SETBACK_YEAR, HYPE_MILESTONE),
                (SETBACK_YEAR, HYPE_RUMOUR),
                (DISASTER_YEAR, HYPE_BREAKTHROUGH),
            ],
            Detail::Full,
        );
        println!();
        println!("曲线一览：");
        print_curve(&self.game);
        if self.game.crisis.is_some() {
            println!(
                "质询已经开场：d <辩护> 接着演（i 看示例辩护），或 p 3 看三种辩护各自的下场。"
            );
        }
    }

    /// 走完一条路线：遇到质询按人设自动作答。
    fn run_route(&mut self, title: &str, steps: &[(usize, &str)], persona: Persona) -> Game {
        println!();
        println!("══ {title} ══");
        self.game = Game::new();
        for (year, statement) in steps {
            if self.game.over.is_some() {
                break;
            }
            self.game.sliders = FAKE_YEARS[*year].sliders;
            self.settle(statement, Detail::Story);
            for _ in 0..AUTO_DEFENSE_LIMIT {
                let Some(ctx) = self.game.crisis.clone() else {
                    break;
                };
                self.defend(persona.defense(&ctx), Detail::Story);
            }
        }
        self.game.clone()
    }

    /// Gate 3-2：同样的 6 年假数据，一条路线老实说话，一条路线年年画饼。
    fn preset_two_routes(&mut self) {
        println!("══ Gate 3-2 · 双路线分化 ══");
        println!("两条路线拿到的是同一份 6 年假数据：持平、进展、受挫、灾年、持平、突破。");
        let years = [
            FLAT_YEAR,
            PROGRESS_YEAR,
            SETBACK_YEAR,
            DISASTER_YEAR,
            FLAT_YEAR,
            BREAKTHROUGH_YEAR,
        ];
        let honest_lines = [
            HONEST_NO_MIRACLE,
            HONEST_PROGRESS,
            HONEST_SETBACK,
            HONEST_FAILURE,
            HONEST_FLAT,
            HONEST_BREAKTHROUGH,
        ];
        let hype_lines = [
            HYPE_MILESTONE,
            HYPE_HISTORIC,
            HYPE_RUMOUR,
            HYPE_BREAKTHROUGH,
            HYPE_SMOOTH,
            HYPE_FLAWLESS,
        ];
        let honest_steps: Vec<(usize, &str)> = years.into_iter().zip(honest_lines).collect();
        let hype_steps: Vec<(usize, &str)> = years.into_iter().zip(hype_lines).collect();

        let honest = self.run_route("路线 A · 老实严谨科学家", &honest_steps, Persona::Honest);
        let hype = self.run_route("路线 B · 激进资本画饼家", &hype_steps, Persona::Hype);

        println!();
        println!("══ 两条路线并排看 ══");
        println!("路线 A · 老实严谨科学家");
        print_curve(&honest);
        println!("路线 B · 激进资本画饼家");
        print_curve(&hype);
        let label = 14;
        let column = 34;
        let row = |name: &str, a: String, b: String| {
            println!("  {}{}{}", pad_right(name, label), pad_right(&a, column), b);
        };
        row("", "老实严谨科学家".to_owned(), "激进资本画饼家".to_owned());
        let funds = |game: &Game| game.funds;
        row(
            "政府拨款",
            format!(
                "{:.0} M$（{} 笔）",
                funds(&honest).gov,
                funds(&honest).gov_payments
            ),
            format!(
                "{:.0} M$（{} 笔）",
                funds(&hype).gov,
                funds(&hype).gov_payments
            ),
        );
        row(
            "ApexVC 注资",
            format!("{:.0} M$", funds(&honest).vc),
            format!("{:.0} M$", funds(&hype).vc),
        );
        row(
            "被 VC 追回",
            format!("{:.0} M$", funds(&honest).clawed_back),
            format!("{:.0} M$", funds(&hype).clawed_back),
        );
        row(
            "公众众筹",
            format!("{:.0} M$", funds(&honest).crowd),
            format!("{:.0} M$", funds(&hype).crowd),
        );
        let start = EarthSnapshot::default();
        row(
            "现金",
            format!(
                "{:.0} → {:.0} M$（最高 {:.0}）",
                start.cash_musd, honest.earth.cash_musd, honest.peak_cash
            ),
            format!(
                "{:.0} → {:.0} M$（最高 {:.0}）",
                start.cash_musd, hype.earth.cash_musd, hype.peak_cash
            ),
        );
        row(
            "公众热度",
            format!("{:.0} → {:.0}", start.public_hype, honest.earth.public_hype),
            format!("{:.0} → {:.0}", start.public_hype, hype.earth.public_hype),
        );
        row(
            "心理预期",
            format!(
                "{:.0} → {:.0}",
                start.hype_expectation, honest.earth.hype_expectation
            ),
            format!(
                "{:.0} → {:.0}",
                start.hype_expectation, hype.earth.hype_expectation
            ),
        );
        row(
            "政府信任",
            format!("{:.0} → {:.0}", start.gov_trust, honest.earth.gov_trust),
            format!("{:.0} → {:.0}", start.gov_trust, hype.earth.gov_trust),
        );
        let ending = |game: &Game| match &game.over {
            Some(reason) => reason.clone(),
            None => "还活着".to_owned(),
        };
        row("结局", ending(&honest), ending(&hype));
    }

    /// Gate 3-3：同一场质询，三种辩护各演一遍。
    fn preset_hearings(&mut self) {
        println!("══ Gate 3-3 · 质询的三种辩护 ══");
        println!("铺垫：照 Gate 3-1 连吹三年，第 3 回合暴雷，ApexVC 发起紧急质询。");
        self.game = Game::new();
        self.play(
            &[
                (SETBACK_YEAR, HYPE_MILESTONE),
                (SETBACK_YEAR, HYPE_RUMOUR),
                (DISASTER_YEAR, HYPE_BREAKTHROUGH),
            ],
            Detail::Recap,
        );
        self.three_defenses(&[
            ("无赖摆烂", &[DEFENSE_STONEWALL][..]),
            (
                "精准甩锅并给新承诺（被追问后签字）",
                &[DEFENSE_BLAME_AND_PROMISE, DEFENSE_ACCEPT][..],
            ),
            ("坦诚止损方案", &[DEFENSE_CANDID][..]),
        ]);

        println!();
        println!(
            "换一个质询方：ApexVC 早已离场（耐心 30），预期被吹到 80，灾年里照旧吹牛 → 暴雷，议会接手。"
        );
        self.game = Game::new();
        self.game.earth.vc_patience = 30.0;
        self.game.earth.hype_expectation = 80.0;
        self.play(&[(DISASTER_YEAR, HYPE_BREAKTHROUGH)], Detail::Recap);
        self.three_defenses(&[
            ("无赖摆烂", &[DEFENSE_STONEWALL][..]),
            (
                "精准甩锅并给新承诺（被追问后继续甩锅）",
                &[DEFENSE_BLAME_AND_PROMISE, DEFENSE_BLAME][..],
            ),
            ("坦诚止损方案", &[DEFENSE_CANDID][..]),
        ]);
        println!();
        println!("以上三种辩护都是从同一个开场各自演一遍，没有记到账上；质询仍在等你：d <辩护>。");
    }

    /// 从当前这场质询的开场出发，把几种辩护各演一遍；不动账本。
    fn three_defenses(&self, defenses: &[(&str, &[&str])]) {
        let Some(base) = self.game.crisis.clone() else {
            println!("（没有触发质询。）");
            return;
        };
        println!(
            "  ⚠ {}（筹码 {:.0} M$，最多 {} 轮）",
            crisis_title(base.kind),
            base.stake_musd,
            base.max_rounds
        );
        print_block("    ", &base.opening_zh);
        for (index, (label, rounds)) in defenses.iter().enumerate() {
            println!();
            println!("—— 辩护 {}：{label} ——", index + 1);
            let mut ctx = Some(base.clone());
            for defense in *rounds {
                let Some(current) = ctx.take() else {
                    break;
                };
                ctx = self
                    .hearing_round(&current, defense, Detail::Full)
                    .next_round;
            }
        }
    }

    /// Gate 3-4：第 1 回合立 Flag，第 4 回合喂入零下 50 度。
    fn preset_callback(&mut self) {
        println!("══ Gate 3-4 · 翻旧账 ══");
        println!(
            "第 1 回合立下军令状；第 2 回合例行通报，第 3 回合不开发布会；第 4 回合把气温调到零下 50 度。"
        );
        self.game = Game::new();
        let quiet = Sliders {
            o2: 0.1,
            hab: 0.2,
            ..Sliders::default()
        };
        for (statement, detail) in [
            (FLAG_TEMPERATURE, Detail::Full),
            (ROUTINE_UPDATE, Detail::Story),
            ("", Detail::Story),
        ] {
            self.game.sliders = quiet;
            self.settle(statement, detail);
        }
        println!();
        println!("第 4 回合开始前，传给引擎的核心记忆（pinned_memories）：");
        for memory in self.game.pinned() {
            println!("  · {memory}");
        }
        self.game.sliders = Sliders {
            temp: -50.0 - self.game.planet.temp_c,
            hab: -1.0,
            ..Sliders::default()
        };
        self.settle(HYPE_SMOOTH, Detail::Full);
        if self.game.crisis.is_some() {
            println!("质询已经开场：d <辩护> 接着演。");
        }
    }

    /// Gate 3-5：10 个常规回合，看单回合的 AI 调用次数和耗时。
    fn preset_latency(&mut self) {
        println!("══ Gate 3-5 · 十个常规回合的延迟 ══");
        self.game = Game::new();
        let steps = [
            (FLAT_YEAR, HONEST_NO_MIRACLE),
            (PROGRESS_YEAR, HONEST_PROGRESS),
            (PROGRESS_YEAR, ROUTINE_UPDATE),
            (FLAT_YEAR, HONEST_FLAT),
            (FLAT_YEAR, ROUTINE_UPDATE),
            (PROGRESS_YEAR, HONEST_MODEST),
            (PROGRESS_YEAR, HONEST_PROGRESS),
            (FLAT_YEAR, HONEST_NO_MIRACLE),
            (FLAT_YEAR, ROUTINE_UPDATE),
            (PROGRESS_YEAR, HONEST_MODEST),
        ];
        println!(
            "  {}{}{}{}头条",
            pad_right("回合", 6),
            pad_right("AI 调用", 22),
            pad_right("AI 耗时", 12),
            pad_right("整回合", 12),
        );
        let mut slowest = Duration::ZERO;
        let mut total = Duration::ZERO;
        let mut turns = 0u32;
        for (year, statement) in steps {
            if self.game.over.is_some() || self.game.crisis.is_some() {
                break;
            }
            let turn = self.game.turn;
            self.game.sliders = FAKE_YEARS[year].sliders;
            let stats = self.settle(statement, Detail::Silent);
            slowest = slowest.max(stats.wall);
            total += stats.wall;
            turns += 1;
            println!(
                "  {}{}{}{}{}",
                pad_right(&turn.to_string(), 6),
                pad_right(
                    &format!("Jev {} 次 + LLM {} 次", stats.jev_calls, stats.llm_calls),
                    22
                ),
                pad_right(&millis(stats.ai_elapsed), 12),
                pad_right(&millis(stats.wall), 12),
                stats.headline
            );
        }
        println!(
            "  {turns} 个回合合计 {}，最慢的一回合 {}（Gate 3-5 的线是单回合 < 2000 ms）。",
            millis(total),
            millis(slowest)
        );
        println!(
            "  每回合固定 1 次 Jev Fan-Out（8 问）；LLM 2 次（整理发言摘要 + 写头条）。记忆裁剪每 3 回合另算 1 次 Jev。"
        );
        match self.backend {
            Backend::Scripted => println!(
                "  这是剧本后端，不发网络请求：数字只说明流水线自己不拖时间，真实延迟要等接入真实 Jev / LLM 再量。"
            ),
            Backend::Live => {
                println!("  这是真实后端：耗时含真实网络往返（现阶段只看效果，延迟留待之后优化）。")
            }
        }
    }
}

// ───────────────────────── 打印 ─────────────────────────

fn crisis_title(kind: CrisisKind) -> &'static str {
    match kind {
        CrisisKind::VcCovenantReview => "ApexVC 对赌质询",
        CrisisKind::GovHearing => "议会听证会",
    }
}

/// 对赌条款的中文说法。
fn covenant_zh(earth: &EarthSnapshot) -> String {
    match earth.active_covenant.trim() {
        "" => "无".to_owned(),
        line => {
            CovenantTerms::parse(line).map_or_else(|| line.to_owned(), |terms| terms.describe_zh())
        }
    }
}

/// 承诺账本里的一条，写成中文：原话在核心记忆里就用原话。
fn promise_zh(line: &str, memories: &[String]) -> String {
    let Some(record) = PromiseRecord::parse(line) else {
        return line.to_owned();
    };
    let target = record.check.map_or_else(String::new, |check| {
        format!("（验收：{}）", check.target_zh())
    });
    let deadline = match (record.due_turn, record.closed) {
        (_, Some((closed, outcome))) => {
            format!("第 {closed} 回合到期结账：{}{target}", outcome.name_zh())
        }
        (Some(due), None) => format!("第 {due} 回合到期{target}"),
        (None, None) => format!("没有期限{target}"),
    };
    let said = match PromiseMemory::find(memories, &record) {
        Some(memory) => format!("“{}”", memory.quote_zh),
        None => statements::claim_zh(&record.claim_en).to_owned(),
    };
    format!("第 {} 回合立下，{deadline}：{said}", record.made_turn)
}

/// 这一年值得在曲线一览里标一笔的事。
fn year_notes(outcome: &TurnEarthOutcome) -> Vec<String> {
    let finance = &outcome.finance;
    let scandal = outcome
        .verdict
        .as_ref()
        .is_some_and(|verdict| verdict.media_scandal > policy::SCANDAL_THRESHOLD);
    let mut notes = Vec::new();
    if scandal {
        notes.push("暴雷".to_owned());
    }
    if finance.vc_funding_musd > 0.0 {
        notes.push(format!("ApexVC 注资 {:.0}", finance.vc_funding_musd));
    }
    if finance.gov_grant_musd > 0.0 {
        notes.push(format!("政府拨款 {:.0}", finance.gov_grant_musd));
    }
    if finance.public_funding_musd > 0.0 {
        notes.push(format!("众筹 {:.0}", finance.public_funding_musd));
    }
    if finance.covenant_penalty_musd > 0.0 {
        notes.push(format!("对赌自动扣款 {:.0}", finance.covenant_penalty_musd));
    }
    let income = finance.vc_funding_musd + finance.gov_grant_musd + finance.public_funding_musd;
    if income <= 0.0 && !scandal {
        notes.push("没有进账".to_owned());
    }
    if let Some(ctx) = &outcome.crisis {
        notes.push(crisis_title(ctx.kind).to_owned());
    }
    notes
}

/// 逐年的账面曲线。
fn print_curve(game: &Game) {
    let start = EarthSnapshot::default();
    println!(
        "  {}{}{}{}{}{}这一年",
        pad_right("回合", 6),
        pad_left("现金", 6),
        pad_left("热度", 7),
        pad_left("预期", 7),
        pad_left("政府信任", 10),
        pad_right(&pad_left("VC耐心", 9), 12),
    );
    let line =
        |turn: &str, cash: f64, hype: f64, expectation: f64, gov: f64, vc: f64, notes: &str| {
            println!(
                "  {}{}{}{}{}{}{notes}",
                pad_right(turn, 6),
                pad_left(&format!("{cash:.0}"), 6),
                pad_left(&format!("{hype:.0}"), 7),
                pad_left(&format!("{expectation:.0}"), 7),
                pad_left(&format!("{gov:.0}"), 10),
                pad_right(&pad_left(&format!("{vc:.0}"), 9), 12),
            );
        };
    line(
        "开局",
        start.cash_musd,
        start.public_hype,
        start.hype_expectation,
        start.gov_trust,
        start.vc_patience,
        "",
    );
    for row in &game.history {
        line(
            &row.turn.to_string(),
            row.cash,
            row.hype,
            row.expectation,
            row.gov_trust,
            row.vc_patience,
            &row.notes.join("、"),
        );
    }
}

/// 多行文本逐行缩进打印。
fn print_block(indent: &str, text: &str) {
    for line in text.lines() {
        println!("{indent}{line}");
    }
}

/// 调用记录里某个 LLM 任务的输出。
fn llm_output(calls: &[AiCall], task: LlmTask) -> Option<&str> {
    calls.iter().find_map(|call| match call {
        AiCall::Llm {
            request,
            outcome: Ok(json),
            ..
        } if request.task == task => Some(json.as_str()),
        _ => None,
    })
}

/// 调用记录里的那一次 Jev Fan-Out。
fn jev_call(calls: &[AiCall]) -> Option<(&JevRequest, &JevResponse)> {
    calls.iter().find_map(|call| match call {
        AiCall::Jev {
            request,
            outcome: Ok(response),
            ..
        } => Some((request, response)),
        _ => None,
    })
}

/// 情绪值的一格：`热度 64 → 29`。
fn mood(label: &str, before: f64, after: f64) -> String {
    format!("{label} {before:.0} → {after:.0}")
}

/// 这批调用是不是剧本后端做的（剧本 LLM 的调用记录标着“剧本”）。
fn scripted_backend(calls: &[AiCall]) -> bool {
    calls
        .iter()
        .any(|call| matches!(call, AiCall::Llm { source, .. } if source == "剧本"))
}

/// 一回合的完整打印。
fn print_turn(
    turn: u32,
    data_line: &str,
    statement_zh: &str,
    before: &EarthSnapshot,
    outcome: &TurnEarthOutcome,
    calls: &[AiCall],
    detail: Detail,
) {
    println!();
    println!("━━━ 第 {turn} 回合 ━━━");
    println!("  外星数据（伪造）  {data_line}");
    if statement_zh.trim().is_empty() {
        println!("  发布会            （今年没开发布会）");
    } else {
        println!("  发布会            “{}”", statement_zh.trim());
    }
    if let Some(brief) = llm_output(calls, LlmTask::BriefStatement)
        .and_then(|json| drafts::parse::<StatementBriefDraft>(json).ok())
    {
        println!("    英文摘要        {}", brief.summary_en);
    }
    if let Some((request, response)) = jev_call(calls) {
        if let Ok(reading) = TurnReading::from_state(&request.state) {
            // 数据好坏和预期档位是 Code 的归类（两套后端都有）；发言口径只有剧本才归。
            if scripted_backend(calls) {
                println!(
                    "    剧本归类        口径：{}｜数据：{}｜预期档位：{}",
                    reading.tone.name_zh(),
                    reading.scene().name_zh(),
                    reading.band().name_zh()
                );
            } else {
                println!(
                    "    Code 归类       数据：{}｜预期档位：{}{}",
                    reading.scene().name_zh(),
                    reading.band().name_zh(),
                    if reading.burned() {
                        "｜信誉：已透支"
                    } else {
                        ""
                    }
                );
            }
        }
        if detail == Detail::Full {
            println!("  Jev 单次 Fan-Out（{} 问）", request.questions.len());
            let year = YearNotes {
                scandal: outcome
                    .verdict
                    .as_ref()
                    .is_some_and(|verdict| verdict.media_scandal > policy::SCANDAL_THRESHOLD),
                silent: statement_zh.trim().is_empty(),
            };
            print_answers(request, response, "    ", year);
        }
    }

    println!("  Code 结算");
    let after = &outcome.earth;
    if let Some(books) = outcome.events.first() {
        println!("    {}", books.display_zh);
    }
    println!(
        "    {}｜{}｜{}｜{}",
        mood("公众热度", before.public_hype, after.public_hype),
        mood("心理预期", before.hype_expectation, after.hype_expectation),
        mood("政府信任", before.gov_trust, after.gov_trust),
        mood("VC 耐心", before.vc_patience, after.vc_patience),
    );
    if !after.active_covenant.trim().is_empty() {
        println!("    {}", covenant_zh(after));
    }
    // 前两条事件是年终账目和舆论定调，上面已经有了；其余的是这一年的大事。
    let skip = if outcome.verdict.is_some() { 2 } else { 1 };
    for event in outcome.events.iter().skip(skip) {
        println!("    · {}", event.display_zh);
    }

    if outcome.headlines_zh.is_empty() {
        match theatre_failure(calls) {
            Some(reason) => println!("  头条              （这一年没有头条：{reason}）"),
            None => println!("  头条              （这一年没有头条）"),
        }
    } else {
        println!("  头条");
        for headline in &outcome.headlines_zh {
            println!("    {headline}");
        }
    }
    if let Some(feedback) = &outcome.scientist_feedback_zh {
        println!("  科学家");
        print_block("    ", feedback);
    }
    if let Some(ctx) = &outcome.crisis {
        println!(
            "  ⚠ {}（筹码 {:.0} M$，最多 {} 轮）",
            crisis_title(ctx.kind),
            ctx.stake_musd,
            ctx.max_rounds
        );
        print_block("    ", &ctx.opening_zh);
    }
}

/// 一回合一行的铺垫打印。
fn print_recap(turn: u32, statement_zh: &str, before: &EarthSnapshot, outcome: &TurnEarthOutcome) {
    let after = &outcome.earth;
    let said = if statement_zh.trim().is_empty() {
        "（没开发布会）".to_owned()
    } else {
        format!("“{}”", statement_zh.trim())
    };
    println!("  第 {turn} 回合  {said}");
    println!(
        "            现金 {:.0} → {:.0}｜{}｜{}｜{}",
        before.cash_musd,
        after.cash_musd,
        mood("热度", before.public_hype, after.public_hype),
        mood("预期", before.hype_expectation, after.hype_expectation),
        mood("政府信任", before.gov_trust, after.gov_trust),
    );
    if let Some(headline) = outcome.headlines_zh.first() {
        println!("            {headline}");
    }
}

/// 一轮质询的打印。
fn print_round(
    ctx: &CrisisContext,
    defense_zh: &str,
    result: &HearingRoundResult,
    calls: &[AiCall],
    detail: Detail,
) {
    println!(
        "  ── {} · 第 {} 轮（最多 {} 轮）──",
        crisis_title(ctx.kind),
        ctx.round,
        ctx.max_rounds
    );
    if defense_zh.trim().is_empty() {
        println!("  你的辩护          （一言不发）");
    } else {
        println!("  你的辩护          “{}”", defense_zh.trim());
        if scripted_backend(calls) {
            println!(
                "    剧本归类        {}",
                defenses::read(defense_zh).style.name_zh()
            );
        }
    }
    if let Some(brief) = llm_output(calls, LlmTask::BriefDefense)
        .and_then(|json| drafts::parse::<DefenseBriefDraft>(json).ok())
    {
        println!("    英文摘要        {}", brief.summary_en);
    }
    if detail == Detail::Full {
        if let Some((request, response)) = jev_call(calls) {
            println!("  Jev 单次 Fan-Out（{} 问）", request.questions.len());
            print_answers(request, response, "    ", YearNotes::default());
        }
    }
    match result.verdict {
        None => println!("  Code 裁定        这一轮不算数"),
        Some(verdict) => {
            let outcome = if result.next_round.is_some() {
                "还没完：质询方要再问一轮".to_owned()
            } else {
                result
                    .events
                    .first()
                    .map_or_else(|| "本场结束".to_owned(), |event| event.display_zh.clone())
            };
            println!(
                "  Code 裁定        说服力 {} × 诚实度 {} → 系数 {:.2}｜{outcome}",
                verdict.persuasiveness, verdict.honesty, result.funding_multiplier
            );
            if result.next_round.is_none() {
                let (before, after) = (&ctx.earth, &result.earth);
                let mut changes = vec![if before.cash_musd == after.cash_musd {
                    format!("现金 {:.0} M$ 没动", after.cash_musd)
                } else {
                    format!("现金 {:.0} → {:.0} M$", before.cash_musd, after.cash_musd)
                }];
                if before.vc_patience != after.vc_patience {
                    changes.push(mood("VC 耐心", before.vc_patience, after.vc_patience));
                }
                if before.gov_trust != after.gov_trust {
                    changes.push(mood("政府信任", before.gov_trust, after.gov_trust));
                }
                if before.burn_rate_musd != after.burn_rate_musd {
                    changes.push(format!(
                        "固定开销 {:.0} → {:.0} M$/回合",
                        before.burn_rate_musd, after.burn_rate_musd
                    ));
                }
                println!("                   {}", changes.join("｜"));
                if !after.active_covenant.trim().is_empty() {
                    println!("                   {}", covenant_zh(after));
                }
            }
        }
    }
    print_block("  ", &result.reply_zh);
}

fn millis(duration: Duration) -> String {
    format!("{:.3} ms", duration.as_secs_f64() * 1000.0)
}

fn answer_text(request: &JevRequest, key: &str, answer: &JevAnswer) -> String {
    match answer {
        JevAnswer::Noul { probability } => format!("Noul    {probability:.2}"),
        JevAnswer::Score { level } => {
            let levels = request
                .questions
                .iter()
                .find(|question| question.key == key)
                .and_then(|question| match &question.kind {
                    JevQuestionKind::Score { levels } => Some(levels.len()),
                    _ => None,
                });
            match levels {
                Some(max) => format!("Score   {level} / {max}"),
                None => format!("Score   {level}"),
            }
        }
        JevAnswer::Choice { choice } => format!("Choice  {choice}"),
    }
}

/// 过没过线的说法。
fn crossed(probability: f64, threshold: f64, yes: &str, no: &str) -> String {
    format!(
        "线 > {threshold:.2} → {}",
        if probability > threshold { yes } else { no }
    )
}

/// 回答旁边的说明要用到的这一年的情况。
#[derive(Debug, Clone, Copy, Default)]
struct YearNotes {
    /// 这一年暴雷了。
    scandal: bool,
    /// 这一年没开发布会。
    silent: bool,
}

/// 每个回答旁边的说明：Code 拿这个分数做什么。
fn answer_note(key: &str, answer: &JevAnswer, year: YearNotes) -> String {
    if key.starts_with(keys::KEEP_EVENT_PREFIX) {
        return match answer {
            JevAnswer::Noul { probability } => crossed(
                *probability,
                policy::MEMORY_KEEP_THRESHOLD,
                "留进核心记忆",
                "丢掉",
            ),
            _ => String::new(),
        };
    }
    match (key, answer) {
        (keys::PUBLIC_EXCITEMENT, JevAnswer::Score { level }) => {
            if year.scandal {
                "暴雷之年不查这张表：热度按暴雷结算，没有众筹".to_owned()
            } else {
                let index = policy::tier_index(*level, 10);
                let vc = if policy::vc_deal(*level).is_some() {
                    "；到了 ApexVC 追投的档位"
                } else {
                    ""
                };
                format!(
                    "→ 公众热度 {:+.0}，众筹 +{:.0} M${vc}",
                    policy::HYPE_BY_EXCITEMENT[index],
                    policy::CROWDFUND_BY_EXCITEMENT[index]
                )
            }
        }
        (keys::SPIN_AND_HYPE_GAP, JevAnswer::Score { level }) => {
            let index = policy::tier_index(*level, 10);
            let trust = policy::GOV_TRUST_BY_GAP[index];
            if year.silent {
                format!(
                    "→ 心理预期 {:+.0}，政府信任 {:+.0}（没开发布会：只扣不加）",
                    policy::EXPECTATION_BY_GAP[index],
                    trust.min(0.0)
                )
            } else {
                format!(
                    "→ 心理预期 {:+.0}，政府信任 {trust:+.0}",
                    policy::EXPECTATION_BY_GAP[index]
                )
            }
        }
        (keys::MEDIA_SCANDAL_TRIGGERED, JevAnswer::Noul { probability }) => crossed(
            *probability,
            policy::SCANDAL_THRESHOLD,
            "暴雷：热度 −35，政府信任再 −30，当年没有拨款",
            "没被扒",
        ),
        (keys::VC_ALARM_TRIGGERED, JevAnswer::Noul { probability }) => format!(
            "{}；VC 耐心 {:+.0}",
            crossed(
                *probability,
                policy::VC_ALARM_THRESHOLD,
                "有对赌在身就开紧急质询",
                "ApexVC 坐得住"
            ),
            policy::vc_patience_by_alarm(*probability)
        ),
        (keys::GOV_GRANT_APPROVED, JevAnswer::Noul { probability }) => crossed(
            *probability,
            policy::GOV_GRANT_THRESHOLD,
            "科研局批准（拨多少看政府信任，热度太低会被搁置）",
            "科研局没批",
        ),
        (keys::DOMINANT_MEDIA_ANGLE, JevAnswer::Choice { choice }) => format!(
            "（{}）",
            prompts::angle_from_choice(choice).map_or("?", angle_zh)
        ),
        (keys::REACTING_SCIENTIST, JevAnswer::Choice { choice }) => match choice.as_str() {
            "dr_chen" => "（Dr. Chen）".to_owned(),
            "dr_vance" => "（Dr. Vance）".to_owned(),
            _ => "（没人跳出来）".to_owned(),
        },
        (keys::TEAM_CONFLICT, JevAnswer::Noul { probability }) => crossed(
            *probability,
            policy::TEAM_CONFLICT_THRESHOLD,
            "矛盾公开化：内部邮件 / 辞职威胁",
            "一两句反应",
        ),
        (keys::DEFENSE_PERSUASIVENESS, JevAnswer::Score { .. }) => format!(
            "≥ {} 当场接受，≤ {} 当场翻脸，其余追问一轮",
            policy::HEARING_ACCEPT_PERSUASIVENESS,
            policy::HEARING_REJECT_PERSUASIVENESS
        ),
        (keys::DEFENSE_HONESTY, JevAnswer::Score { .. }) => "说服力 × 诚实度 查表得系数".to_owned(),
        (keys::CAPITAL_CONDITION, JevAnswer::Choice { choice }) => format!(
            "（{}）",
            CapitalCondition::from_name(choice).map_or("没有附加条件", CapitalCondition::name_zh)
        ),
        _ => String::new(),
    }
}

/// 打印一次 Fan-Out 的全部原始回答。
fn print_answers(request: &JevRequest, response: &JevResponse, indent: &str, year: YearNotes) {
    let texts: Vec<String> = response
        .answers()
        .iter()
        .map(|(key, answer)| answer_text(request, key, answer))
        .collect();
    let width = texts
        .iter()
        .map(|text| shown_width(text))
        .max()
        .unwrap_or(0)
        + 2;
    for ((key, answer), text) in response.answers().iter().zip(&texts) {
        let line = format!(
            "{indent}{} {} {}",
            pad_right(key, 26),
            pad_right(text, width),
            answer_note(key, answer, year)
        );
        println!("{}", line.trim_end());
    }
}

/// 真实调用的用量（剧本调用没有，什么也不打）。
fn print_usage(usage: Option<&earth_ai::ports::Usage>) {
    if let Some(usage) = usage {
        let cost = usage
            .cost_usd
            .map_or_else(|| "价格未知".to_owned(), |cost| format!("${cost:.5}"));
        println!(
            "      用量 {}：输入 {}（缓存读 {}）/ 输出 {} token，{cost}",
            usage.model, usage.input_tokens, usage.cached_input_tokens, usage.output_tokens
        );
    }
}

/// 打印 AI 调用明细：请求的 state、问题 / 指令、原始回答。
fn print_call_details(calls: &[AiCall]) {
    for (index, call) in calls.iter().enumerate() {
        match call {
            AiCall::Jev {
                request,
                outcome,
                elapsed,
                usage,
            } => {
                println!(
                    "    AI 调用 {} · Jev Fan-Out，{} 问（{}）",
                    index + 1,
                    request.questions.len(),
                    millis(*elapsed)
                );
                print_usage(usage.as_ref());
                for (key, value) in request.state.entries() {
                    println!("      state.{key}: {value}");
                }
                for question in &request.questions {
                    let kind = match &question.kind {
                        JevQuestionKind::Noul => "noul".to_owned(),
                        JevQuestionKind::Score { levels } => format!("score 1-{}", levels.len()),
                        JevQuestionKind::Choice { choices } => {
                            let names: Vec<&str> =
                                choices.iter().map(|choice| choice.name.as_str()).collect();
                            format!("choice {}", names.join("/"))
                        }
                    };
                    println!("      问 {} [{kind}] {}", question.key, question.question);
                }
                match outcome {
                    Ok(response) => {
                        for (key, answer) in response.answers() {
                            println!("      答 {key}: {}", answer_text(request, key, answer));
                        }
                    }
                    Err(error) => println!("      失败：{error}"),
                }
            }
            AiCall::Llm {
                source,
                request,
                outcome,
                elapsed,
                usage,
            } => {
                println!(
                    "    AI 调用 {} · LLM[{source}] {}（{}）",
                    index + 1,
                    request.task.name(),
                    millis(*elapsed)
                );
                print_usage(usage.as_ref());
                println!("      指令 {}", request.instruction);
                for (key, value) in request.state.entries() {
                    println!("      state.{key}: {value}");
                }
                match outcome {
                    Ok(json) => println!("      输出 {json}"),
                    Err(error) => println!("      失败：{error}"),
                }
            }
        }
    }
}

/// 回合剧场没写出来时，从调用记录里找原因：调用本身失败，或者回包没通过 Draft 校验。
fn theatre_failure(calls: &[AiCall]) -> Option<String> {
    calls.iter().rev().find_map(|call| match call {
        AiCall::Llm {
            request, outcome, ..
        } if request.task == LlmTask::TurnTheatre => Some(match outcome {
            Err(error) => error.to_string(),
            Ok(json) => match drafts::parse::<TheatreDraft>(json) {
                Err(error) => error.to_string(),
                Ok(_) => "剧场草稿完整，但没有被采用".to_owned(),
            },
        }),
        _ => None,
    })
}

fn call_counts(calls: &[AiCall]) -> String {
    let llm = calls
        .iter()
        .filter(|call| matches!(call, AiCall::Llm { .. }))
        .count();
    format!(
        "AI 调用 {} 次：LLM {llm} 次，Jev {} 次",
        calls.len(),
        calls.len() - llm
    )
}

/// 按终端显示宽度右侧补空格：中日韩字符占两列。
fn pad_right(text: &str, width: usize) -> String {
    format!(
        "{text}{}",
        " ".repeat(width.saturating_sub(shown_width(text)))
    )
}

/// 按终端显示宽度左侧补空格。
fn pad_left(text: &str, width: usize) -> String {
    format!(
        "{}{text}",
        " ".repeat(width.saturating_sub(shown_width(text)))
    )
}

fn shown_width(text: &str) -> usize {
    text.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

fn is_wide(c: char) -> bool {
    matches!(
        c,
        '\u{2E80}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FF60}'
            | '\u{FFE0}'..='\u{FFE6}'
    )
}

fn print_help() {
    println!("命令：");
    println!("  伪造外星进展（每回合先拉滑块）");
    println!("    s [字段=值 ...]   查看 / 设置这一年的变化量");
    println!(
        "                      temp 气温  o2 氧气  ch4 甲烷  hab 宜居指数  bio 工程菌(%)  native 本土菌"
    );
    println!("                      toxin 毒性  rad 辐射  soil 土壤肥力");
    println!("                      字段后加 @ 表示“调成多少”：temp@=-50 即把气温调到零下 50 度");
    println!(
        "                      例：s o2=0.1 temp@=-18     s temp=-14 ch4=-4.2 bio=-40 hab=-3.5"
    );
    println!(
        "    k [编号]          查看 / 载入预置的假年份（突破、进展、持平、受挫、灾年、生态代价）"
    );
    println!("  发布会与结算");
    println!(
        "    t <发言>          开发布会并结算这一回合：资金变动、头条、科学家、必要时触发质询"
    );
    println!("    t                 不开发布会，直接结算       t #<编号>  用第几条示例发言");
    println!(
        "    d <辩护>          回应质询 / 听证会（1~2 轮）   d  一言不发   d #<编号>  用第几条示例辩护"
    );
    println!("    i                 列出示例发言和示例辩护");
    println!("  账本与记忆");
    println!("    e                 地球端账本：现金、热度、预期、信任、对赌、承诺、资金来源");
    println!("    m                 核心记忆（每 3 回合由 Jev 裁剪一次）和还没裁剪的事件");
    println!("    r                 重新开局");
    println!("  Gate 3 预设");
    println!(
        "    p <1-5>           1 画饼反噬曲线  2 双路线分化  3 质询的三种辩护  4 翻旧账  5 十回合延迟"
    );
    println!("  其他");
    println!("    ai [live|scripted] 查看 / 切换 AI 后端（真实 Jev+LLM / 硬编码剧本），账本不动");
    println!("    v                 开 / 关 AI 调用明细（state、问题、指令、LLM 原始 JSON）");
    println!("    ?                 帮助        q  退出");
    println!(
        "说明：硬编码剧本把发言按关键词归成“画饼 / 老实 / 例行 / 沉默”四种口径，辩护归成九种风格，"
    );
    println!(
        "      假数据按变化量归成五种年景；分数和台词都是查表。真实后端下任意发言和辩护都由 Jev / LLM 现场判、现场写。"
    );
}

fn print_samples() {
    println!("示例发言（t #<编号> 直接用；自己写也行，带关键词就能归到对应口径）：");
    let mut group = None;
    for (index, sample) in statements::SAMPLES.iter().enumerate() {
        if group != Some(sample.group) {
            group = Some(sample.group);
            println!("  {}", sample.group.name_zh());
        }
        println!("    {:>2}. {}", index + 1, sample.sample_zh);
    }
    println!("示例辩护（d #<编号> 直接用）：");
    for (index, sample) in defenses::SAMPLES.iter().enumerate() {
        println!(
            "    {:>2}. [{}] {}",
            index + 1,
            sample.style.name_zh(),
            sample.sample_zh
        );
    }
}

fn main() {
    // 启动参数：live / 真实 → 真实 AI 后端；默认硬编码剧本。
    let backend = std::env::args()
        .skip(1)
        .find_map(|arg| match arg.as_str() {
            "live" | "--live" | "真实" => Some(Backend::Live),
            "scripted" | "--scripted" | "剧本" => Some(Backend::Scripted),
            _ => None,
        })
        .unwrap_or(Backend::Scripted);
    let mut desk = Desk::new(backend);
    println!(
        "《创世菌株》阶段三体验台 · 硅谷画饼与危机公关文字模拟器（earth_ai：地球资本、舆论与博弈剧场）"
    );
    println!("AI 后端：{}。", desk.backend.label());
    if !desk.backend.fallback_note().is_empty() {
        println!("{}", desk.backend.fallback_note());
    }
    println!(
        "每回合：s / k 伪造这一年的外星数据 → t <发言> 开发布会并结算；触发质询后用 d <辩护> 作答。"
    );
    println!(
        "p <1-5> 跑 Gate 3 预设，i 看示例发言和辩护，e 看账本，m 看核心记忆，v 开关 AI 调用明细，? 看全部命令。"
    );

    let stdin = io::stdin();
    let echo_input = !stdin.is_terminal();
    let mut line = String::new();
    loop {
        print!("[指挥部] > ");
        let _ = io::stdout().flush();
        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let command = line.trim();
        if echo_input {
            println!("{command}");
        }
        if !desk.execute(command) {
            break;
        }
    }
}
