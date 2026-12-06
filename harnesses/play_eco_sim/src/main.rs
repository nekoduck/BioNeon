//! [Gate 1 验收台] 阶段一独立人工体验测试台：终端里的「锈铁荒漠」生态沙盒。
//!
//! 只通过契约接口 `contracts::IEcoSimEngine`（`Box<dyn IEcoSimEngine>`）驱动仿真，
//! 顺带验证接口本身足以支撑一局游玩。零 AI、零资金限制、火箭免费无限发射。
//!
//! 运行：`cargo run -p play_eco_sim [-- <seed>]`

use std::io::{self, BufRead, Write};

use contracts::{
    HABITABILITY_WIN_THRESHOLD, IEcoSimEngine, MVP_TOTAL_TURNS, PayloadTier, PlanetDelta,
    PlanetSnapshot, StrainCategory, StrainPatch, StrainSpec, StrainTraits, WorldEvent,
};
use eco_sim::{
    ATP_BUDGET, EcoSimEngine, GENE_TABLE, HABITABLE_O2_PCT, HABITABLE_TEMP_C, RADIATION_SAFE_IDX,
    SOIL_ARABLE, TOXIN_SAFE_IDX, assemble_strain, chassis, genes_of,
};

const DEFAULT_SEED: u64 = 42;
const MAX_LAUNCHES_PER_COMMAND: u32 = 20;
const BAR_WIDTH: usize = 20;

/// `(类别, 命令代号, 中文名)`。
const CATEGORIES: [(StrainCategory, &str, &str); 3] = [
    (StrainCategory::Bacteria, "b", "细菌"),
    (StrainCategory::Fungi, "f", "真菌"),
    (StrainCategory::Virus, "v", "病毒"),
];

fn main() {
    let seed = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(DEFAULT_SEED);
    let mut session = Session::new(seed);

    println!("《创世菌株》阶段一验收台 · 锈铁荒漠 (Rust-1) 生态沙盒");
    println!(
        "零 AI、零资金限制、火箭免费无限发射。目标：{MVP_TOTAL_TURNS} 年内宜居度 ≥ {HABITABILITY_WIN_THRESHOLD:.0}。"
    );
    print_help();
    session.print_status();

    let stdin = io::stdin();
    let mut line = String::new();
    loop {
        if session.finished() {
            print!("\n[已终局] > ");
        } else {
            print!("\n[第 {} 年] > ", session.planet.turn);
        }
        let _ = io::stdout().flush();

        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let args: Vec<&str> = line.split_whitespace().collect();
        match args.as_slice() {
            [] => session.advance(1),
            ["t", years] => match years.parse::<u32>() {
                Ok(years) if years > 0 => session.advance(years),
                _ => println!("用法：t <年数>"),
            },
            ["g"] => print_genes(),
            ["n", category, gene_numbers @ ..] => session.design(category, gene_numbers),
            ["l", launch_args @ ..] => session.launch(launch_args),
            ["x", design] => session.queue_patch(design),
            ["s"] => session.print_status(),
            ["h"] => session.print_history(),
            ["r"] => session.reset(session.seed),
            ["r", seed] => match seed.parse::<u64>() {
                Ok(seed) => session.reset(seed),
                Err(_) => println!("用法：r [seed]"),
            },
            ["?"] => print_help(),
            ["q"] => break,
            _ => println!("未知命令，输入 ? 查看帮助。"),
        }
    }
}

/// 历史曲线表的一行。
struct HistoryRow {
    planet: PlanetSnapshot,
    strain_biomass: f64,
}

struct Session {
    engine: Box<dyn IEcoSimEngine>,
    seed: u64,
    planet: PlanetSnapshot,
    /// 第 0 行是开局状态，之后每结算一年追加一行。
    history: Vec<HistoryRow>,
    /// 已组装的菌株设计；重开时保留，方便用同一套操作复现。
    designs: Vec<StrainSpec>,
    /// 等待随下一次结算注入的外部补丁。
    queued_patches: Vec<StrainPatch>,
}

impl Session {
    fn new(seed: u64) -> Self {
        let mut engine: Box<dyn IEcoSimEngine> = Box::new(EcoSimEngine::default());
        let planet = engine.init_planet(seed);
        let history = vec![HistoryRow {
            planet: planet.clone(),
            strain_biomass: 0.0,
        }];
        Self {
            engine,
            seed,
            planet,
            history,
            designs: Vec::new(),
            queued_patches: Vec::new(),
        }
    }

    fn reset(&mut self, seed: u64) {
        self.seed = seed;
        self.planet = self.engine.init_planet(seed);
        self.history = vec![HistoryRow {
            planet: self.planet.clone(),
            strain_biomass: 0.0,
        }];
        self.queued_patches.clear();
        println!("已重开（seed {seed}），菌株设计库保留。");
        self.print_status();
    }

    fn finished(&self) -> bool {
        self.planet.turn > MVP_TOTAL_TURNS
    }

    /// 推进若干年：每年一次 `step_turn`。
    fn advance(&mut self, years: u32) {
        for _ in 0..years {
            if self.finished() {
                println!("本局 {MVP_TOTAL_TURNS} 年已结束。输入 h 看全程曲线，r 重开。");
                return;
            }
            let patches = std::mem::take(&mut self.queued_patches);
            let (planet, delta, events) = self.engine.step_turn(&patches);
            self.planet = planet;
            let strain_biomass: f64 = self.engine.strains().iter().map(|s| s.biomass).sum();
            self.history.push(HistoryRow {
                planet: self.planet.clone(),
                strain_biomass,
            });
            self.print_turn_report(&delta, &events);
            if self.finished() {
                self.print_verdict();
            }
        }
    }

    /// 勾选预设基因组装菌株，并调用 `validate_strain_budget` 校验 ATP 预算。
    fn design(&mut self, category: &str, gene_numbers: &[&str]) {
        let Some(category) = parse_category(category) else {
            println!("类别代号：b=细菌 f=真菌 v=病毒。例：n b 1 5");
            return;
        };
        let catalog: Vec<_> = genes_of(category).collect();
        let mut gene_ids = Vec::new();
        for raw in gene_numbers {
            let picked = raw.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            match picked.and_then(|index| catalog.get(index)) {
                Some(gene) => gene_ids.push(gene.id),
                None => {
                    println!(
                        "无效的基因序号「{raw}」：该类别可选 1 ~ {}（输入 g 查看）。",
                        catalog.len()
                    );
                    return;
                }
            }
        }
        let serial = self.designs.len() + 1;
        let id = format!("S{serial}");
        let name = format!("{}-{serial}", category_zh(category));
        match assemble_strain(&id, &name, category, &gene_ids) {
            Ok(strain) => {
                let budget = self.engine.validate_strain_budget(&strain);
                println!("已加入设计库：");
                print_design(serial, &strain, budget);
                self.designs.push(strain);
            }
            Err(reason) => println!("组装失败：{reason}"),
        }
    }

    /// 免费发射：调用 `deploy_strain`。着陆结果随下一次结算的事件公布。
    fn launch(&mut self, args: &[&str]) {
        let Some(strain) = args.first().and_then(|raw| self.design_at(raw)).cloned() else {
            println!("用法：l <设计序号> [p|a] [次数]（先用 n 组装菌株）");
            return;
        };
        let tier = match args.get(1).copied() {
            None | Some("a") => PayloadTier::Ark,
            Some("p") => PayloadTier::Probe,
            Some(_) => {
                println!("载荷等级：p=探针 a=方舟");
                return;
            }
        };
        let count = match args.get(2).map(|raw| raw.parse::<u32>()) {
            None => 1,
            Some(Ok(count)) if (1..=MAX_LAUNCHES_PER_COMMAND).contains(&count) => count,
            Some(_) => {
                println!("发射次数需为 1 ~ {MAX_LAUNCHES_PER_COMMAND}。");
                return;
            }
        };
        for _ in 0..count {
            self.engine.deploy_strain(strain.clone(), tier);
        }
        let vehicle = match tier {
            PayloadTier::Probe => "探针",
            PayloadTier::Ark => "方舟",
        };
        println!(
            "已发射 {count} 艘{vehicle}，搭载 {}「{}」。着陆结果随下一次结算公布。",
            strain.id, strain.name
        );
    }

    /// 排队一个硬编码的外部补丁，下一次结算时经 `step_turn(external_patches)` 注入。
    fn queue_patch(&mut self, raw: &str) {
        let Some(design) = self.design_at(raw) else {
            println!("用法：x <设计序号>");
            return;
        };
        let patch = demo_patch(&design.id);
        println!(
            "已为 {}「{}」排队补丁「{}」：{}（副作用：{}）。下一次结算时生效。",
            design.id, design.name, patch.name_zh, patch.mechanism_zh, patch.hidden_side_effect_zh
        );
        self.queued_patches.push(patch);
    }

    fn design_at(&self, raw: &str) -> Option<&StrainSpec> {
        let index = raw.parse::<usize>().ok()?.checked_sub(1)?;
        self.designs.get(index)
    }

    fn print_status(&self) {
        let p = &self.planet;
        println!();
        if self.finished() {
            println!("── 终局 · 锈铁荒漠 Rust-1（seed {}）──", self.seed);
        } else {
            println!(
                "── 第 {} 年初 · 锈铁荒漠 Rust-1（seed {}）──",
                p.turn, self.seed
            );
        }
        println!(
            "  温度 {:>7.2} °C   目标 {:.0} ~ {:.0}",
            p.temp_c, HABITABLE_TEMP_C.0, HABITABLE_TEMP_C.1
        );
        println!(
            "  氧气 {:>7.2} %    目标 {:.0} ~ {:.0}",
            p.o2_pct, HABITABLE_O2_PCT.0, HABITABLE_O2_PCT.1
        );
        println!("  甲烷 {:>7.2} %    CO2 {:.2} %", p.ch4_pct, p.co2_pct);
        println!(
            "  毒素 {:>7.1}      目标 ≤ {TOXIN_SAFE_IDX:.0}",
            p.toxin_idx
        );
        println!(
            "  辐射 {:>7.1}      目标 ≤ {RADIATION_SAFE_IDX:.0}",
            p.radiation_idx
        );
        println!(
            "  土壤 {:>7.1}      目标 ≥ {SOIL_ARABLE:.0}",
            p.soil_fertility
        );
        println!("  本土生物量 {:.1}", p.native_biomass);
        println!(
            "  宜居度 [{}] {:.1} / {HABITABILITY_WIN_THRESHOLD:.0}",
            bar(p.habitability, 100.0),
            p.habitability
        );
        self.print_colonies(None);
        if self.designs.is_empty() {
            println!("  设计库：（空，用 n 组装菌株）");
        } else {
            println!("  设计库：");
            for (index, strain) in self.designs.iter().enumerate() {
                print_design(
                    index + 1,
                    strain,
                    self.engine.validate_strain_budget(strain),
                );
            }
        }
    }

    fn print_colonies(&self, delta: Option<&PlanetDelta>) {
        let colonies = self.engine.strains();
        if colonies.is_empty() {
            println!("  在轨菌群：（无）");
            return;
        }
        println!("  在轨菌群：");
        for colony in colonies {
            let change = delta
                .and_then(|d| d.strains.iter().find(|s| s.strain_id == colony.id))
                .map(|s| format!(" ({:+.2})", s.after - s.before))
                .unwrap_or_default();
            let state = if colony.biomass > 0.0 {
                ""
            } else {
                "  已灭绝"
            };
            println!(
                "    {}「{}」[{}] 生物量 {:.2}{change}{state}",
                colony.id,
                colony.name,
                category_zh(colony.category),
                colony.biomass
            );
        }
    }

    fn print_turn_report(&self, delta: &PlanetDelta, events: &[WorldEvent]) {
        let p = &self.planet;
        println!();
        println!("══ 第 {} 年结算 ══", delta.turn);
        println!(
            "  温度 {:.2} °C ({:+.2})   氧气 {:.2} % ({:+.2})   甲烷 {:.2} % ({:+.2})   CO2 {:.2} % ({:+.2})",
            p.temp_c,
            delta.temp_c,
            p.o2_pct,
            delta.o2_pct,
            p.ch4_pct,
            delta.ch4_pct,
            p.co2_pct,
            delta.co2_pct
        );
        println!(
            "  毒素 {:.1} ({:+.1})   辐射 {:.1} ({:+.1})   土壤 {:.1} ({:+.1})   本土生物量 {:.1} ({:+.1})",
            p.toxin_idx,
            delta.toxin_idx,
            p.radiation_idx,
            delta.radiation_idx,
            p.soil_fertility,
            delta.soil_fertility,
            p.native_biomass,
            delta.native_biomass
        );
        println!(
            "  宜居度 [{}] {:.1} ({:+.1})",
            bar(p.habitability, 100.0),
            p.habitability,
            delta.habitability
        );
        self.print_colonies(Some(delta));
        if !events.is_empty() {
            println!("  事件：");
            for event in events {
                println!("    · {}", event.display_zh);
            }
        }
    }

    /// 全程曲线表：一行一年，死因从数值变化里直接读出来。
    fn print_history(&self) {
        println!();
        // 表头按终端显示宽度手工对齐（一个汉字占两列）。
        println!(" 年     温度     O2%    CH4%    CO2%   毒素   辐射   土壤   本土    菌群   宜居");
        for row in &self.history {
            let p = &row.planet;
            println!(
                "{:>3} {:>8.1} {:>7.2} {:>7.2} {:>7.2} {:>6.1} {:>6.1} {:>6.1} {:>6.1} {:>7.1} {:>6.1}",
                p.turn - 1,
                p.temp_c,
                p.o2_pct,
                p.ch4_pct,
                p.co2_pct,
                p.toxin_idx,
                p.radiation_idx,
                p.soil_fertility,
                p.native_biomass,
                row.strain_biomass,
                p.habitability
            );
        }
        println!("（年 = 已结算年数；温度 °C；菌群 = 全部在轨菌株生物量合计）");
    }

    fn print_verdict(&self) {
        let best = self
            .history
            .iter()
            .map(|row| row.planet.habitability)
            .fold(0.0, f64::max);
        println!();
        if best >= HABITABILITY_WIN_THRESHOLD {
            println!("★ 终局：{MVP_TOTAL_TURNS} 年内宜居度最高达到 {best:.1}，达成宜居胜利。");
        } else {
            println!(
                "✗ 终局：{MVP_TOTAL_TURNS} 年内宜居度最高 {best:.1}，未达 {HABITABILITY_WIN_THRESHOLD:.0}。"
            );
        }
        println!("  输入 h 看全程曲线，r 重开（设计库保留），q 退出。");
    }
}

/// 演示用的硬编码外部补丁（阶段二接入后由 bio_ai 产出）。
fn demo_patch(target_strain_id: &str) -> StrainPatch {
    StrainPatch {
        target_strain_id: target_strain_id.to_string(),
        name_zh: "低温休眠壳".to_string(),
        mechanism_zh: "遇低温自动合成海藻糖外壳进入休眠，最低存活温度再降 15°C".to_string(),
        hidden_side_effect_zh: "维持休眠壳额外耗能，分裂略微变慢".to_string(),
        fact_en: "Cold-triggered trehalose dormancy shell: survives 15C colder, costs +1 ATP, \
                  divides slightly slower."
            .to_string(),
        modifiers: StrainTraits {
            temp_min: -15.0,
            atp_cost: 1.0,
            growth_rate: -0.05,
            ..StrainTraits::ZERO
        },
    }
}

fn print_help() {
    println!();
    println!("命令：");
    println!("  g                          查看 18 个预设基因");
    println!("  n <b|f|v> <基因序号...>     组装菌株并校验 ATP 预算，例：n b 1 5");
    println!("  l <设计序号> [p|a] [次数]   发射：p=探针 a=方舟（默认方舟 1 次），例：l 1 a 3");
    println!("  x <设计序号>               给该菌株排队一个硬编码外部补丁（下次结算生效）");
    println!("  回车                       推进 1 年；t <年数> 连续推进");
    println!("  s 状态   h 全程曲线表   r [seed] 重开   ? 帮助   q 退出");
}

fn print_genes() {
    println!();
    for (category, key, label) in CATEGORIES {
        println!(
            "【{label}】类别代号 {key} · 底盘 ATP {:.1}",
            chassis(category).atp_cost
        );
        for (index, gene) in genes_of(category).enumerate() {
            println!(
                "  {}. {}  [{}] ATP {:.1} · {}",
                index + 1,
                gene.name_zh,
                gene.track.zh(),
                gene.effects.atp_cost,
                gene.effect_zh
            );
        }
    }
    println!("单株 ATP 预算 {ATP_BUDGET:.0}：超出则增殖变慢，超出过多落地即饿死。");
}

fn print_design(serial: usize, strain: &StrainSpec, (viable, overload): (bool, f64)) {
    let t = &strain.traits;
    let genes: Vec<&str> = strain
        .preset_genes
        .iter()
        .filter_map(|id| GENE_TABLE.iter().find(|gene| gene.id == id))
        .map(|gene| gene.name_zh)
        .collect();
    let genes = if genes.is_empty() {
        "（纯底盘）".to_string()
    } else {
        genes.join(" + ")
    };
    println!(
        "    #{serial} {}「{}」[{}] 基因：{genes}",
        strain.id,
        strain.name,
        category_zh(strain.category)
    );
    println!(
        "       ATP {:.1} / {ATP_BUDGET:.0}   增殖 {:.2}   产氧 {:+.1}   产甲烷 {:+.1}   降毒 {:.1}   造土 {:.1}   压制本土 {:.1}",
        t.atp_cost,
        t.growth_rate,
        t.o2_delta,
        t.ch4_delta,
        t.toxin_clear_rate,
        t.soil_build_rate,
        t.native_suppress_rate
    );
    println!(
        "       耐温 {:.0} ~ {:.0} °C   抗辐射 {:.0}   变异风险 {:.2}",
        t.temp_min, t.temp_max, t.radiation_resist, t.mutation_risk
    );
    let verdict = if viable {
        "可存活"
    } else {
        "不可存活，落地即饿死"
    };
    println!(
        "       预算校验：{verdict}（ATP 过载 {:.0}%）",
        overload * 100.0
    );
}

fn parse_category(key: &str) -> Option<StrainCategory> {
    CATEGORIES
        .iter()
        .find(|(_, code, _)| *code == key)
        .map(|(category, _, _)| *category)
}

fn category_zh(category: StrainCategory) -> &'static str {
    CATEGORIES
        .iter()
        .find(|(candidate, _, _)| *candidate == category)
        .map(|(_, _, label)| *label)
        .unwrap_or("未知")
}

/// ASCII 进度条。
fn bar(value: f64, max: f64) -> String {
    let filled = ((value / max).clamp(0.0, 1.0) * BAR_WIDTH as f64).round() as usize;
    format!("{}{}", "#".repeat(filled), ".".repeat(BAR_WIDTH - filled))
}
