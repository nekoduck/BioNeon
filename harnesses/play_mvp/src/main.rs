//! 《创世菌株》阶段四体验台 · 双屏 MVP
//!
//! 左屏外星观测站、右屏地球指挥部，一局 20 回合。体验台只通过 `ITurnOrchestrator` 驱动游戏、
//! 只拿它给的 `GameView` / `TurnReport` 画屏幕：三个模块在编排器后面，体验台看不见它们。
//!
//! 用法：`cargo run -p play_mvp [-- [scripted] [stack] [随机种子]]`
//! - 默认是真实装配：阶段一的真实仿真 + 阶段二、三接真实 Jev / LLM（读环境变量里的 key），
//!   装配失败时报错退出，不回退。
//! - `scripted`：阶段二、三换成硬编码剧本，不发网络请求，同样的操作每次结果一样（回归基线）。
//! - `stack`：两屏上下排（左屏在上、右屏在下），一行 73 格；默认左右并排，一行 149 格。
//!   终端不够宽时自动上下排，游戏里输入 `w` 随时切换。

mod labels;
mod panels;
mod presets;
mod samples;
mod screen;

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use contracts::{
    AiCallRecord, CommandRejection, GamePhase, GameView, HABITABILITY_WIN_THRESHOLD,
    ITurnOrchestrator, MVP_TOTAL_TURNS, PayloadTier, StrainCategory, StrainDesign,
    SynthesisOutcome, TurnReport,
};
use orchestrator::TurnOrchestrator;

use panels::Style;
use presets::{PRESETS, Preset};
use samples::{DEFENSES, IDEAS, STATEMENTS, Sample};
use screen::{FULL_WIDTH, PANEL_WIDTH, bar, pad_right, rule, side_by_side, wrap};

const DEFAULT_SEED: u64 = 42;
const DEFAULT_SAVE_PATH: &str = "target/play_mvp/save.json";
/// 一条预设路线最多替玩家敲这么多步，防止写错的路线转不出来。
const PRESET_STEP_LIMIT: usize = 400;

struct App {
    game: Box<dyn ITurnOrchestrator>,
    live: bool,
    style: Style,
    /// 上下排版（窄终端用）；默认左右并排。
    stacked: bool,
    /// 输入不是终端（管道、重定向）时把命令回显出来，日志才看得懂。
    echo_input: bool,
    /// 最近一次存档：路径和存档那一刻的双屏视图。读档后拿来核对。
    last_save: Option<(String, GameView)>,
}

fn main() {
    let mut live = true;
    let mut stacked = false;
    let mut seed = DEFAULT_SEED;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "live" => live = true,
            "scripted" => live = false,
            "stack" => stacked = true,
            other => match other.parse::<u64>() {
                Ok(value) => seed = value,
                Err(_) => {
                    eprintln!("用法：play_mvp [scripted] [stack] [随机种子]（种子是非负整数）");
                    std::process::exit(2);
                }
            },
        }
    }

    let game: Box<dyn ITurnOrchestrator> = if live {
        match TurnOrchestrator::live_from_env(seed) {
            Ok(game) => Box::new(game),
            Err(reason) => {
                eprintln!("真实 AI 后端装配失败：{reason}（不想联网就加参数 scripted 用硬编码剧本）");
                std::process::exit(2);
            }
        }
    } else {
        Box::new(TurnOrchestrator::scripted(seed))
    };

    // 终端不够宽就上下排：并排的两屏被终端折行以后没法看。
    let narrow = terminal_columns().filter(|columns| !stacked && *columns < FULL_WIDTH);
    let mut app = App {
        game,
        live,
        style: Style {
            color: io::stdout().is_terminal(),
            verbose: false,
        },
        stacked: stacked || narrow.is_some(),
        echo_input: !io::stdin().is_terminal(),
        last_save: None,
    };
    app.banner();
    if let Some(columns) = narrow {
        println!(
            "终端宽 {columns} 列，左右并排要 {FULL_WIDTH} 列：先用上下排（左屏在上、右屏在下）。"
        );
        println!("拉宽终端后输入 w 切回并排。");
    }
    app.show_screen();
    app.run();
}

impl App {
    fn banner(&self) {
        println!(
            "《创世菌株》阶段四体验台 · 双屏 MVP（主循环编排器总装：eco_sim + bio_ai + earth_ai）"
        );
        if self.live {
            println!("装配：阶段一真实仿真 + 阶段二、三真实 AI 后端（Jev / LLM，会发网络请求）。");
        } else {
            println!(
                "装配：阶段一真实仿真 + 阶段二、三硬编码剧本，不发网络请求；编排器的规则表是硬编码的。"
            );
        }
        println!(
            "每回合：g 看基因 → n 组装 → x 魔改 → l 发射 → t <发言> 结束本回合；触发质询后 d <辩护> 作答。"
        );
        println!(
            "p 列出预设路线，i 看示例发言 / 辩护 / 脑洞，save / load 存读档，b 回放战报，? 看全部命令。"
        );
    }

    fn run(&mut self) {
        let stdin = io::stdin();
        loop {
            print!("{}", self.prompt());
            // 提示符刷不出来不影响游戏。
            let _ = io::stdout().flush();
            let mut line = String::new();
            match stdin.lock().read_line(&mut line) {
                Ok(0) | Err(_) => {
                    println!();
                    break;
                }
                Ok(_) => {}
            }
            let line = line.trim();
            if self.echo_input {
                println!("{line}");
            }
            if !self.dispatch(line) {
                break;
            }
        }
    }

    fn prompt(&self) -> String {
        let view = self.game.view();
        format!(
            "[第 {} 回合 · {}] > ",
            view.turn,
            labels::phase_zh(view.phase)
        )
    }

    /// 执行一条命令。返回 `false` 表示退出。
    fn dispatch(&mut self, line: &str) -> bool {
        let (head, rest) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(head, rest)| (head, rest.trim()));
        match head {
            "" => {}
            "?" | "help" => self.help(),
            "q" | "quit" | "exit" => return false,
            "g" => self.genes(),
            "n" => self.design(rest),
            "x" => self.customize(rest),
            "l" => self.launch(rest),
            "t" => self.end_turn(rest),
            "d" => self.defend(rest),
            "s" => self.show_screen(),
            "h" => self.table(),
            "b" => self.replay(rest),
            "m" => self.memories(),
            "a" => self.ai_ledger(),
            "i" => self.samples(),
            "save" => self.save(rest),
            "load" => self.load(rest),
            "p" => self.preset(rest),
            "r" => self.restart(rest),
            "v" => {
                self.style.verbose = !self.style.verbose;
                println!(
                    "后台调试明细（Jev 原始分、英文事实、隐藏副作用、每一步耗时）：{}",
                    if self.style.verbose { "开" } else { "关" }
                );
            }
            "w" => {
                self.stacked = !self.stacked;
                println!(
                    "排版：{}",
                    if self.stacked {
                        "上下排（先左屏后右屏）"
                    } else {
                        "左右并排"
                    }
                );
            }
            // `#` 开头的一行是注释：录日志时给一段操作起个标题，游戏不理会它。
            note if note.starts_with('#') => {}
            other => println!("未知命令：{other}（? 看全部命令）"),
        }
        true
    }

    // ───────────────────────── 画屏幕 ─────────────────────────

    fn print_panels(&self, left: &[String], right: &[String]) {
        if self.stacked {
            for line in left.iter().chain(right) {
                println!("{line}");
            }
        } else {
            for line in side_by_side(left, right) {
                println!("{line}");
            }
        }
    }

    fn full_width(&self) -> usize {
        if self.stacked {
            PANEL_WIDTH
        } else {
            FULL_WIDTH
        }
    }

    fn print_wrapped(&self, first: &str, rest: &str, text: &str) {
        for line in wrap(first, rest, text, self.full_width()) {
            println!("{line}");
        }
    }

    /// 重画双屏：左屏外星观测站，右屏地球指挥部。
    fn show_screen(&self) {
        let view = self.game.view();
        let reports = self.game.battle_report();
        let title = match (view.phase, reports.last()) {
            (GamePhase::Planning, None) => format!("第 {} 回合 · 战前备战", view.turn),
            (GamePhase::Planning, Some(last)) => format!(
                "第 {} 回合结算完毕 → 第 {} 回合 · 战前备战",
                last.turn, view.turn
            ),
            (GamePhase::Crisis, _) => format!("第 {} 回合 · 危机中断", view.turn),
            (GamePhase::Over, _) => format!("第 {} 回合结算完毕 · 游戏结束", view.turn),
        };
        println!("{}", rule(&title, self.full_width()));
        self.print_panels(
            &panels::observatory(&view, &reports, self.style),
            &panels::headquarters(&view, &reports, self.style),
        );
        if let Some(ending) = &view.ending {
            println!(
                "{}",
                rule(
                    &format!(
                        "结局 · {} · 第 {} 回合",
                        labels::ending_zh(ending.ending),
                        ending.turn
                    ),
                    self.full_width()
                )
            );
            self.print_wrapped(" ", " ", &ending.summary_zh);
            println!(" b <回合> 回放任意一回合 · h 逐回合数据表 · save 存档 · r 重开 · p 预设路线");
        }
    }

    fn reject(rejection: &CommandRejection) {
        println!("  × {}", rejection.message_zh);
    }

    // ───────────────────────── 左屏的操作 ─────────────────────────

    fn genes(&self) {
        let obs = self.game.view().observatory;
        println!(
            "基因目录（ATP 预算 {}；一株菌只能选同一类的基因，能耗超过预算落地会饿死）",
            labels::trim_number(obs.atp_budget, 1)
        );
        for (letter, category) in [
            ("b", StrainCategory::Bacteria),
            ("f", StrainCategory::Fungi),
            ("v", StrainCategory::Virus),
        ] {
            println!("【{}】n {letter} <序号...>", labels::category_zh(category));
            for (index, gene) in obs
                .gene_catalog
                .iter()
                .filter(|gene| gene.category == category)
                .enumerate()
            {
                println!(
                    "  {} {} ATP {:>3}  {}",
                    index + 1,
                    pad_right(&gene.name_zh, 26),
                    labels::trim_number(gene.atp_cost, 1),
                    gene.effect_zh
                );
            }
        }
        println!("  （每类底盘自带一份基础能耗，组装后的总 ATP 见图纸）");
    }

    fn design_card(&self, design: &StrainDesign) {
        let obs = self.game.view().observatory;
        let number = obs
            .designs
            .iter()
            .position(|known| known.strain.id == design.strain.id)
            .map_or_else(String::new, |index| format!("#{} ", index + 1));
        println!("  图纸 {number}{} {}", design.strain.id, design.strain.name);
        self.print_wrapped(
            "  ",
            "  ",
            &format!(
                "ATP {} / {} {} · {}",
                labels::trim_number(design.strain.atp_cost, 1),
                labels::trim_number(obs.atp_budget, 1),
                bar(design.strain.atp_cost, obs.atp_budget, 10),
                labels::traits_zh(&design.strain)
            ),
        );
        if !design.viable {
            println!(
                "  ▲ ATP 超支（过载 {}）：能发射，但落地会饿死",
                labels::trim_number(design.atp_overload, 2)
            );
        }
    }

    /// `n <b|f|v> <基因序号...> [名字]`
    fn design(&mut self, rest: &str) {
        let mut tokens = rest.split_whitespace();
        let category = match tokens.next() {
            Some("b") => StrainCategory::Bacteria,
            Some("f") => StrainCategory::Fungi,
            Some("v") => StrainCategory::Virus,
            _ => {
                println!("用法：n <b|f|v> <基因序号...> [名字]，例：n b 2 3（g 看基因目录）");
                return;
            }
        };
        let catalog: Vec<String> = self
            .game
            .view()
            .observatory
            .gene_catalog
            .into_iter()
            .filter(|gene| gene.category == category)
            .map(|gene| gene.id)
            .collect();
        let mut gene_ids = Vec::new();
        let mut name_parts: Vec<&str> = Vec::new();
        for token in tokens {
            match token.parse::<usize>() {
                Ok(number) if name_parts.is_empty() => {
                    let Some(id) = number.checked_sub(1).and_then(|index| catalog.get(index))
                    else {
                        println!(
                            "  × {}只有 1 ~ {} 号基因（g 看基因目录）",
                            labels::category_zh(category),
                            catalog.len()
                        );
                        return;
                    };
                    gene_ids.push(id.clone());
                }
                _ => name_parts.push(token),
            }
        }
        match self
            .game
            .design_strain(category, &gene_ids, &name_parts.join(" "))
        {
            Ok(design) => {
                println!("基因工坊 · 组装完成");
                self.design_card(&design);
            }
            Err(rejection) => Self::reject(&rejection),
        }
    }

    /// 把 `3`、`#3` 或 `strain-3` 换成图纸 ID。
    fn design_id(&self, token: &str) -> Option<String> {
        let designs = self.game.view().observatory.designs;
        let token = token.trim_start_matches('#');
        if let Ok(number) = token.parse::<usize>() {
            return number
                .checked_sub(1)
                .and_then(|index| designs.get(index))
                .map(|design| design.strain.id.clone());
        }
        designs
            .iter()
            .find(|design| design.strain.id == token)
            .map(|design| design.strain.id.clone())
    }

    /// 命令里点名的图纸。没写图纸号就给用法；写了却找不到，说清楚工坊里现在有哪些。
    fn require_design(&self, token: Option<&str>, usage_zh: &str) -> Option<String> {
        let Some(token) = token.filter(|token| !token.is_empty()) else {
            println!("用法：{usage_zh}");
            return None;
        };
        let found = self.design_id(token);
        if found.is_none() {
            match self.game.view().observatory.designs.len() {
                0 => println!("  × 基因工坊里还没有图纸：先用 n 组装一份（例：n b 2 3）"),
                count => println!("  × 没有图纸 {token}：基因工坊里现在有 {count} 份，从 #1 编号"),
            }
        }
        found
    }

    /// `x <图纸#> <脑洞>` / `x <图纸#> #n`
    fn customize(&mut self, rest: &str) {
        let (target, idea) = rest
            .split_once(char::is_whitespace)
            .map_or((rest, ""), |(target, idea)| (target, idea.trim()));
        let Some(design_id) = self.require_design(
            Some(target),
            "x <图纸#> <脑洞>，例：x 1 给产氧菌加装休眠壳，遇低温自动沉睡（x 1 #1 用示例脑洞）",
        ) else {
            return;
        };
        let idea = match samples::resolve(idea, &IDEAS) {
            Ok(idea) => idea.to_owned(),
            Err(count) => {
                println!("  × 没有这条示例脑洞：#1 ~ #{count}（i 查看）");
                return;
            }
        };
        let started = Instant::now();
        let calls_before = self.game.ai_calls().len();
        let record = match self.game.customize_strain(&design_id, &idea) {
            Ok(record) => record,
            Err(rejection) => {
                Self::reject(&rejection);
                return;
            }
        };
        println!(
            "基因工坊 · 自由魔改（在 {design_id} 上）：“{}”",
            record.idea_zh
        );
        let result = &record.result;
        match (result.outcome, &record.new_design_id) {
            (SynthesisOutcome::Synthesized, Some(new_id)) => {
                println!("  合成成功 → 新图纸 {new_id}（原图纸 {design_id} 不变）");
                if let Some(patch) = &result.patch {
                    self.print_wrapped(
                        "  性状 ",
                        "       ",
                        &format!("「{}」{}", patch.trait_name_zh, patch.mechanism_zh),
                    );
                    println!("  数值 {}", labels::modifiers_zh(&patch.modifiers));
                    if self.style.verbose {
                        self.print_wrapped(
                            "  隐藏副作用 ",
                            "             ",
                            &patch.hidden_side_effect_zh,
                        );
                    }
                }
                let designs = self.game.view().observatory.designs;
                if let Some(design) = designs.iter().find(|design| &design.strain.id == new_id) {
                    self.design_card(design);
                }
            }
            (outcome, _) => {
                println!("  {}", labels::synthesis_zh(outcome));
                if let Some(reason) = &result.rejection_reason_zh {
                    self.print_wrapped("  ", "  ", reason);
                }
            }
        }
        if self.style.verbose {
            if let Some(verdict) = &result.verdict {
                println!(
                    "  Jev 许愿词条 {:.2} · 生物合理性 {}/5 · ATP 惩罚档 {}/5 · 基因不稳定 {}/5 · 伦理争议 {:.2}",
                    verdict.is_godmode_cheat,
                    verdict.scientific_plausibility,
                    verdict.atp_penalty_tier,
                    verdict.mutation_instability,
                    verdict.ethical_controversy
                );
            }
        }
        self.timing(started, calls_before);
    }

    /// `l <图纸#> [p|a] [发数]`
    fn launch(&mut self, rest: &str) {
        let mut tokens = rest.split_whitespace();
        let Some(design_id) = self.require_design(
            tokens.next(),
            "l <图纸#> [p|a] [发数]，p 探针 / a 方舟，默认方舟 1 发，例：l 1 a",
        ) else {
            return;
        };
        let mut payload_tier = PayloadTier::Ark;
        let mut count = 1_usize;
        for token in tokens {
            match token {
                "p" => payload_tier = PayloadTier::Probe,
                "a" => payload_tier = PayloadTier::Ark,
                other => match other.parse::<usize>() {
                    Ok(value) if (1..=10).contains(&value) => count = value,
                    _ => {
                        println!("  × 看不懂 {other}：载具写 p 或 a，发数写 1 ~ 10");
                        return;
                    }
                },
            }
        }
        for _ in 0..count {
            match self.game.launch(&design_id, payload_tier) {
                Ok(record) => {
                    println!(
                        "发射场 · {}升空：{}，发射费 {:.0} M$，现金剩 {:.0} M$（回合结算时着陆）",
                        labels::tier_zh(record.payload_tier),
                        record.strain_name,
                        record.fee_musd,
                        record.cash_after_musd
                    );
                    if let Some(rider) = &record.commercial_rider_zh {
                        println!("  按 ApexVC 的条件，这一发捎上了参股公司的商业菌株「{rider}」");
                    }
                }
                Err(rejection) => {
                    Self::reject(&rejection);
                    return;
                }
            }
        }
    }

    // ───────────────────────── 右屏的操作 ─────────────────────────

    /// `t [发言]`：定下发布会口径并结束本回合。
    fn end_turn(&mut self, rest: &str) {
        let statement = match samples::resolve(rest, &STATEMENTS) {
            Ok(statement) => statement.to_owned(),
            Err(count) => {
                println!("  × 没有这条示例发言：#1 ~ #{count}（i 查看）");
                return;
            }
        };
        let started = Instant::now();
        let calls_before = self.game.ai_calls().len();
        match self.game.execute_turn(&statement) {
            Ok(_) => {
                self.show_screen();
                self.timing(started, calls_before);
            }
            Err(rejection) => Self::reject(&rejection),
        }
    }

    /// `d <辩护>`：回应质询。
    fn defend(&mut self, rest: &str) {
        let defense = match samples::resolve(rest, &DEFENSES) {
            Ok(defense) => defense.to_owned(),
            Err(count) => {
                println!("  × 没有这条示例辩护：#1 ~ #{count}（i 查看）");
                return;
            }
        };
        let started = Instant::now();
        let calls_before = self.game.ai_calls().len();
        match self.game.answer_crisis(&defense) {
            Ok(_) => {
                self.show_screen();
                self.timing(started, calls_before);
            }
            Err(rejection) => Self::reject(&rejection),
        }
    }

    /// 真实 AI 后端下每一步都报耗时和这一步的 AI 用量；硬编码装配只在调试明细里报耗时。
    /// 真实 AI 后端下一局结束时，再报一遍整局的 AI 总账。
    fn timing(&self, started: Instant, calls_before: usize) {
        if self.live || self.style.verbose {
            println!("（这一步耗时 {:.3} 秒）", started.elapsed().as_secs_f64());
        }
        if !self.live {
            return;
        }
        let calls = self.game.ai_calls();
        let step_calls = &calls[calls_before.min(calls.len())..];
        if !step_calls.is_empty() {
            println!("（{}）", ai_summary(step_calls));
            if self.style.verbose {
                for call in step_calls {
                    println!("  {}", ai_call_line(call));
                }
            }
        }
        if self.game.view().ending.is_some() {
            self.ai_ledger();
        }
    }

    /// `a`：这一局的 AI 调用总账，逐回合一行。
    fn ai_ledger(&self) {
        let calls = self.game.ai_calls();
        if calls.is_empty() {
            println!(
                "AI 调用总账：还没有记录（硬编码装配不发 AI 请求，不记；真实装配从第一次调用开始记）。"
            );
            return;
        }
        println!("AI 调用总账（逐回合）：");
        let last_turn = calls.iter().map(|call| call.turn).max().unwrap_or(0);
        for turn in 1..=last_turn {
            let turn_calls: Vec<AiCallRecord> = calls
                .iter()
                .filter(|call| call.turn == turn)
                .cloned()
                .collect();
            if !turn_calls.is_empty() {
                println!("  第 {turn:>2} 回合 · {}", ai_summary(&turn_calls));
            }
        }
        println!("  整局     · {}", ai_summary(&calls));
    }

    fn memories(&self) {
        let memories = self.game.view().headquarters.pinned_memories;
        if memories.is_empty() {
            println!("核心记忆：还没有。");
            return;
        }
        println!(
            "核心记忆 {} 条（喂给地球端 AI 的英文事实：裁剪留下的长期记忆 + 还没轮到裁剪的近期大事）",
            memories.len()
        );
        for memory in &memories {
            self.print_wrapped("  · ", "    ", memory);
        }
    }

    // ───────────────────────── 战报 ─────────────────────────

    /// 逐回合数据表：左屏的读数和右屏的账本并排。
    fn table(&self) {
        let reports = self.game.battle_report();
        if reports.is_empty() {
            println!("还没有结算过任何回合。");
            return;
        }
        println!(
            "回合 │   气温   氧气   甲烷 宜居 工程菌 状态球 │  现金 热度 预期 政府   VC │ 这一回合"
        );
        for report in &reports {
            let engineered: f64 = report.strains.iter().map(|strain| strain.biomass).sum();
            println!(
                "  {:>2} │ {:>6.1} {:>6.1} {:>6.1} {:>4.0} {:>6.0} {} │ {:>5.0} {:>4.0} {:>4.0} {:>4.0} {:>4.0} │ {}",
                report.turn,
                report.planet.temp_c,
                report.planet.o2_pct,
                report.planet.ch4_pct,
                report.planet.habitability,
                engineered,
                pad_right(labels::look_zh(report.planet_look).0, 6),
                report.earth.cash_musd,
                report.earth.public_hype,
                report.earth.hype_expectation,
                report.earth.gov_trust,
                report.earth.vc_patience,
                year_notes(report)
            );
        }
    }

    /// `b <回合>` / `b all`：回放战报。
    fn replay(&self, rest: &str) {
        let reports = self.game.battle_report();
        if reports.is_empty() {
            println!("还没有结算过任何回合。");
            return;
        }
        let chosen: Vec<&TurnReport> = match rest {
            "all" => reports.iter().collect(),
            other => match other.parse::<u32>() {
                Ok(turn) => reports
                    .iter()
                    .filter(|report| report.turn == turn)
                    .collect(),
                Err(_) => Vec::new(),
            },
        };
        if chosen.is_empty() {
            let available = match reports.len() {
                1 => "现在只有第 1 回合".to_string(),
                count => format!("现在有第 1 ~ {count} 回合"),
            };
            println!(
                "用法：b <回合> 回放那一回合的完整战报，b all 从头放到尾（{available}；h 看逐回合数据表）"
            );
            return;
        }
        for report in chosen {
            println!(
                "{}",
                rule(
                    &format!("战报回放 · 第 {} 回合", report.turn),
                    self.full_width()
                )
            );
            self.print_panels(
                &panels::observatory_of_year(report, self.style),
                &panels::headquarters_of_year(report, self.style),
            );
            if report.awaiting_defense {
                println!(" （这一回合还停在质询上，等玩家的辩护）");
            }
            if let Some(ending) = &report.ending {
                self.print_wrapped(
                    &format!(" 结局 · {}：", labels::ending_zh(ending.ending)),
                    " ",
                    &ending.summary_zh,
                );
            }
        }
    }

    // ───────────────────────── 存档 / 读档 / 重开 ─────────────────────────

    fn save(&mut self, rest: &str) {
        let path = if rest.is_empty() {
            DEFAULT_SAVE_PATH
        } else {
            rest
        };
        let text = self.game.save();
        if let Some(parent) = Path::new(path).parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                println!("  × 建不了存档目录 {}：{error}", parent.display());
                return;
            }
        }
        match std::fs::write(path, &text) {
            Ok(()) => {
                let view = self.game.view();
                println!(
                    "已存档：{path}（第 {} 回合 · {}，{} 回合战报，{} KB）",
                    view.turn,
                    labels::phase_zh(view.phase),
                    self.game.battle_report().len(),
                    text.len().div_ceil(1024)
                );
                self.last_save = Some((path.to_owned(), view));
            }
            Err(error) => println!("  × 写不了存档 {path}：{error}"),
        }
    }

    fn load(&mut self, rest: &str) {
        let path = if rest.is_empty() {
            DEFAULT_SAVE_PATH
        } else {
            rest
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                println!("  × 读不了存档 {path}：{error}");
                return;
            }
        };
        match self.game.load(&text) {
            Ok(view) => {
                println!(
                    "已读档：{path} → 第 {} 回合 · {}，{} 回合战报可回放",
                    view.turn,
                    labels::phase_zh(view.phase),
                    self.game.battle_report().len()
                );
                if let Some((saved_path, saved_view)) = &self.last_save {
                    if saved_path == path {
                        println!(
                            "  核对：读回来的双屏视图与存档那一刻{}",
                            if *saved_view == view {
                                "逐字段一致"
                            } else {
                                "不一致（这是个问题）"
                            }
                        );
                    }
                }
                self.show_screen();
            }
            Err(rejection) => Self::reject(&rejection),
        }
    }

    fn restart(&mut self, rest: &str) {
        let seed = if rest.is_empty() {
            self.game.view().seed
        } else {
            match rest.parse::<u64>() {
                Ok(seed) => seed,
                Err(_) => {
                    println!("用法：r [随机种子]（非负整数；不写就沿用当前种子）");
                    return;
                }
            }
        };
        self.game.new_game(seed);
        println!("重开一局，随机种子 {seed}（种子只影响探针着陆）。");
        self.show_screen();
    }

    // ───────────────────────── 预设路线 ─────────────────────────

    fn preset(&mut self, rest: &str) {
        let chosen = rest
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| PRESETS.get(index));
        let Some(preset) = chosen else {
            println!("预设路线（p <序号> 运行，会先重开一局）：");
            for (index, preset) in PRESETS.iter().enumerate() {
                println!("  {} {}", index + 1, preset.title_zh);
                self.print_wrapped("      ", "      ", preset.goal_zh);
            }
            return;
        };
        self.run_preset(preset);
    }

    /// 像玩家敲命令一样把命令回显出来再执行。
    fn typed(&mut self, command: &str) {
        println!("{}{command}", self.prompt());
        self.dispatch(command);
    }

    fn run_preset(&mut self, preset: &Preset) {
        println!(
            "{}",
            rule(
                &format!("预设路线 · {}", preset.title_zh),
                self.full_width()
            )
        );
        self.print_wrapped(" ", " ", preset.goal_zh);
        let seed = self.game.view().seed;
        self.typed(&format!("r {seed}"));

        let mut done = vec![false; preset.moves.len()];
        for _ in 0..PRESET_STEP_LIMIT {
            let view = self.game.view();
            match view.phase {
                GamePhase::Over => return,
                GamePhase::Planning => {
                    let pending = preset
                        .moves
                        .iter()
                        .enumerate()
                        .find(|(index, (turn, _))| *turn == view.turn && !done[*index]);
                    match pending {
                        // 这一组里可能有读档、重开：敲完重新看一眼现在是第几回合。
                        Some((index, (_, commands))) => {
                            done[index] = true;
                            for command in *commands {
                                self.typed(command);
                            }
                        }
                        None => self.typed(format!("t {}", (preset.statement)(view.turn)).trim()),
                    }
                }
                GamePhase::Crisis => {
                    let Some(crisis) = &view.headquarters.crisis else {
                        println!("  × 状态是质询，但没有质询上下文：路线中止");
                        return;
                    };
                    self.typed(&format!(
                        "d {}",
                        (preset.defense)(crisis.kind, crisis.round)
                    ));
                }
            }
        }
        println!("  × 预设路线敲了 {PRESET_STEP_LIMIT} 步还没打完：路线中止");
    }

    // ───────────────────────── 帮助 ─────────────────────────

    fn samples(&self) {
        let list = |title: &str, usage: &str, samples: &[Sample]| {
            println!("{title}（{usage}）");
            for (index, sample) in samples.iter().enumerate() {
                self.print_wrapped(
                    &format!("  #{} {} ", index + 1, pad_right(sample.label_zh, 16)),
                    "                      ",
                    sample.text_zh,
                );
            }
        };
        list("示例发言", "t #n", &STATEMENTS);
        list("示例辩护", "d #n", &DEFENSES);
        list("示例魔改脑洞", "x <图纸#> #n", &IDEAS);
    }

    fn help(&self) {
        let view = self.game.view();
        let obs = &view.observatory;
        let hq = &view.headquarters;
        println!("左屏 · 外星观测站");
        println!("  g                          基因目录（18 个预设基因）");
        println!(
            "  n <b|f|v> <序号...> [名字]   组装一份图纸（b 细菌 / f 真菌 / v 病毒），例：n b 2 3"
        );
        println!(
            "  x <图纸#> <脑洞>            自由文本魔改，合成成功会得到一份新图纸；x 1 #1 用示例脑洞"
        );
        println!(
            "  l <图纸#> [p|a] [发数]      发射：p 探针 {:.0} M$ / a 方舟 {:.0} M$，默认方舟 1 发，回合结算时着陆",
            obs.probe_fee_musd, obs.ark_fee_musd
        );
        println!("右屏 · 地球指挥部");
        println!(
            "  t <发言>                   定下本回合发布会的口径并结束本回合；t #n 用示例；只输入 t = 不开发布会"
        );
        println!("  d <辩护>                   回应质询 / 听证会（1~2 轮）；d #n 用示例辩护");
        println!("  m                          核心记忆");
        println!(
            "  a                          AI 调用总账：逐回合的调用次数、等待时间、token 和成本"
        );
        println!("其它");
        println!("  s / h                      重画双屏 / 逐回合数据表");
        println!("  b <回合> / b all           战报回放");
        println!("  save [文件] / load [文件]   存档 / 读档（默认 {DEFAULT_SAVE_PATH}）");
        println!("  r [种子] / p [序号]         重开 / 预设路线");
        println!("  i                          示例发言、辩护、脑洞");
        println!("  v / w                      开关后台调试明细 / 切换左右并排与上下排");
        println!("  ? / q                      帮助 / 退出");
        println!("  # <文字>                   注释行：什么也不做（录日志时给一段操作起标题）");
        println!("规则");
        println!(
            "  · 一局 {MVP_TOTAL_TURNS} 回合（一回合是锈铁荒漠上的一年），宜居指数到 {HABITABILITY_WIN_THRESHOLD:.0} 即胜利；五项得分见左屏读数表。"
        );
        println!(
            "  · 败北：回合结算后现金小于 0；公众热度或政府信任连续 {} 回合不高于 {:.0}；星球冻成冰球（均温 ≤ {:.0}°C）且落过地的工程菌全灭。",
            hq.collapse_turns, hq.collapse_level, obs.iceball_temp_c
        );
        println!(
            "  · 一回合的顺序：备战（组装 / 魔改 / 发射）→ 物理推演 → 生态突变（补丁下回合生效）→ 地球结算 → 质询。"
        );
        println!("  · 发言是在本回合的数据出来之前定的口径；说了什么、数据怎样，结算时一起算账。");
        println!("  · 每 3 回合做一次记忆归档：留下来的大事会被媒体和资方翻旧账。");
    }
}

/// 一批 AI 调用的小结：几次、等了多久、多少 token、多少钱。
fn ai_summary(calls: &[AiCallRecord]) -> String {
    let jev = calls.iter().filter(|call| call.task == "jev").count();
    let failed = calls.iter().filter(|call| call.error_zh.is_some()).count();
    let total_ms: u64 = calls.iter().map(|call| call.latency_ms).sum();
    let slowest_ms = calls.iter().map(|call| call.latency_ms).max().unwrap_or(0);
    let input: u64 = calls.iter().map(|call| call.input_tokens).sum();
    let output: u64 = calls.iter().map(|call| call.output_tokens).sum();
    let priced: f64 = calls.iter().filter_map(|call| call.cost_usd).sum();
    let unpriced = calls.iter().filter(|call| call.cost_usd.is_none()).count();
    let mut summary = format!(
        "AI 调用 {} 次（Jev {jev} / LLM {}），串行合计 {:.1} 秒，最慢一次 {:.1} 秒；token 入 {input} / 出 {output}；计价 ${priced:.4}",
        calls.len(),
        calls.len() - jev,
        total_ms as f64 / 1000.0,
        slowest_ms as f64 / 1000.0,
    );
    if unpriced > 0 {
        summary.push_str(&format!(
            "，另 {unpriced} 次没有价目（Jev / DeepSeek 只记 token）"
        ));
    }
    if failed > 0 {
        summary.push_str(&format!("；失败 {failed} 次"));
    }
    summary
}

/// 一次 AI 调用的明细行（调试明细里看）。
fn ai_call_line(call: &AiCallRecord) -> String {
    let cost = call
        .cost_usd
        .map_or_else(|| "无价目".to_owned(), |cost| format!("${cost:.5}"));
    let mut line = format!(
        "· {} {} [{}] {} {}：{:.1} 秒，token {}/{}，{cost}",
        labels::module_zh(call.module),
        call.step,
        call.provider,
        call.task,
        call.model,
        call.latency_ms as f64 / 1000.0,
        call.input_tokens,
        call.output_tokens,
    );
    if let Some(error) = &call.error_zh {
        line.push_str(&format!("；失败：{error}"));
    }
    line
}

/// 终端有多少列。输出不是终端，或者问不到（没有 `stty`），返回 `None`，按够宽处理。
fn terminal_columns() -> Option<usize> {
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        return None;
    }
    let output = Command::new("stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // `stty size` 输出“行数 列数”。
    String::from_utf8(output.stdout)
        .ok()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// 逐回合数据表最后一栏：这一回合值得记一笔的事。
fn year_notes(report: &TurnReport) -> String {
    let finance = &report.earth_outcome.finance;
    let mut notes = Vec::new();
    for tier in [PayloadTier::Ark, PayloadTier::Probe] {
        let count = report
            .launches
            .iter()
            .filter(|launch| launch.payload_tier == tier)
            .count();
        if count > 0 {
            notes.push(format!("{}×{count}", labels::tier_zh(tier)));
        }
    }
    for (name, amount) in [
        ("拨款", finance.gov_grant_musd),
        ("VC", finance.vc_funding_musd),
        ("众筹", finance.public_funding_musd),
    ] {
        if amount > 0.0 {
            notes.push(format!("{name}{amount:.0}"));
        }
    }
    if finance.covenant_penalty_musd > 0.0 {
        notes.push(format!("违约扣款{:.0}", finance.covenant_penalty_musd));
    }
    if let Some(verdict) = &report.earth_outcome.verdict {
        notes.push(format!("舆论:{}", labels::angle_zh(verdict.media_angle)));
    }
    if let Some(exchange) = report.hearing.first() {
        notes.push(labels::crisis_zh(exchange.kind).0.to_owned());
    }
    if let Some(mutation) = &report.mutation {
        notes.push(format!("突变「{}」", mutation.name_zh));
    }
    if let Some(ending) = &report.ending {
        notes.push(format!("结局:{}", labels::ending_zh(ending.ending)));
    }
    notes.join(" ")
}
