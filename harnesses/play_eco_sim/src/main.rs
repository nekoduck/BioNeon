//! [Gate 1 验收台] 阶段一独立人工体验测试台：零 AI、零资金限制、火箭免费无限发射。
//!
//! 引擎只通过 `dyn IEcoSimEngine` 的四个接口方法驱动；
//! 菌群存量从 `PlanetDelta::strain_biomass` 读回，着陆结果从事件里读回。

use std::io::{self, BufRead, IsTerminal, Write};

use contracts::{
    HABITABILITY_WIN_THRESHOLD, IEcoSimEngine, MVP_TOTAL_TURNS, PayloadTier, PlanetDelta,
    PlanetSnapshot, StrainCategory, StrainModifiers, StrainPatch, StrainSpec, WorldEvent,
};
use eco_sim::{EcoSimEngine, atmosphere, ecology, genes, planet};

const DEFAULT_SEED: u64 = 42;
const MAX_LAUNCHES_PER_COMMAND: u32 = 20;
const CHART_ROWS: usize = 5;
const DEMO_PATCH_NAME: &str = "低温休眠壳";

/// 预设脚本：一串和手动输入完全相同的命令。
struct Preset {
    name: &'static str,
    expect: &'static str,
    commands: &'static [&'static str],
}

const PRESETS: [Preset; 4] = [
    Preset {
        name: "盲目造氧流",
        expect: "只发产氧菌：氧气烧光甲烷，星球冻成冰球",
        commands: &["n b 1", "l 1 a 3", "t 20", "h", "c"],
    },
    Preset {
        name: "稳健先升温流",
        expect: "先用产甲烷菌升温融冰，温度达标后再造氧",
        commands: &[
            "n b 2 3", "n b 1", "l 1 a", "t 6", "l 2 a", "t 14", "h", "c",
        ],
    },
    Preset {
        name: "病毒劫持本土菌流",
        expect: "病毒压制并改写本土菌，真菌改土降毒，全程不用细菌",
        commands: &[
            "n v 1 3", "n f 1 2", "n v 2", "l 1 a", "t 2", "l 2 a", "t 4", "l 3 a", "t 14", "h",
            "c",
        ],
    },
    Preset {
        name: "全能神菌",
        expect: "高抗辐射 + 极寒存活 + 极速繁殖 + 高产氧：ATP 超支饿死",
        commands: &["n b 1 4 5 6", "l 1 a", "t 3", "h"],
    },
];

/// 玩家组装的一个菌株设计，以及它在星球上的存量。
struct Design {
    spec: StrainSpec,
    /// 在轨菌量，从每年的 `PlanetDelta::strain_biomass` 读回。
    stock: f64,
    launched: bool,
    /// 已发射、还没经过一次结算。
    awaiting_landing: bool,
    /// 打过的补丁名。
    patches: Vec<String>,
}

/// 一年结算后的记录；第 0 条是开局。
struct YearRecord {
    year: u32,
    planet: PlanetSnapshot,
    strain_total: f64,
}

struct Session {
    engine: Box<dyn IEcoSimEngine>,
    seed: u64,
    planet: PlanetSnapshot,
    designs: Vec<Design>,
    queued_patches: Vec<StrainPatch>,
    history: Vec<YearRecord>,
    won_at: Option<u32>,
}

impl Session {
    fn new(seed: u64) -> Self {
        let mut engine: Box<dyn IEcoSimEngine> = Box::new(EcoSimEngine::default());
        let planet = engine.init_planet(seed);
        Self {
            engine,
            seed,
            history: vec![YearRecord {
                year: 0,
                planet: planet.clone(),
                strain_total: 0.0,
            }],
            planet,
            designs: Vec::new(),
            queued_patches: Vec::new(),
            won_at: None,
        }
    }

    fn game_over(&self) -> bool {
        self.planet.turn > MVP_TOTAL_TURNS
    }

    fn prompt(&self) -> String {
        if self.game_over() {
            "[已结束] >".to_owned()
        } else {
            format!("[第 {} 年] >", self.planet.turn)
        }
    }

    /// 执行一条命令；返回 `false` 表示退出。
    fn execute(&mut self, line: &str) -> bool {
        let mut words = line.split_whitespace();
        let Some(command) = words.next() else {
            self.advance(1);
            return true;
        };
        let args: Vec<&str> = words.collect();
        match command {
            "q" | "quit" | "exit" => return false,
            "?" | "help" => print_help(),
            "g" => print_genes(),
            "n" => self.new_design(&args),
            "l" => self.launch(&args),
            "x" => self.queue_patch(&args),
            "t" => match args.first().map(|text| text.parse::<u32>()) {
                None => self.advance(1),
                Some(Ok(years)) if years >= 1 => self.advance(years),
                Some(_) => println!("用法：t <年数>，例：t 5"),
            },
            "s" => self.print_status(),
            "h" => self.print_history(),
            "c" => self.print_curves(),
            "p" => self.run_preset(&args),
            "r" => self.restart(&args),
            other => println!("未知命令：{other}（输入 ? 查看帮助）"),
        }
        true
    }

    /// 把 1 起始的设计序号解析成下标。
    fn design_index(&self, arg: Option<&&str>) -> Option<usize> {
        let number = arg?.parse::<usize>().ok()?;
        (1..=self.designs.len())
            .contains(&number)
            .then(|| number - 1)
    }

    fn new_design(&mut self, args: &[&str]) {
        let Some(category) = args.first().and_then(|letter| parse_category(letter)) else {
            println!("用法：n <b|f|v> <基因序号...>（b 细菌 / f 真菌 / v 病毒），例：n b 2 3");
            return;
        };
        let catalog = genes::genes_of(category);
        let mut picked = Vec::new();
        for arg in &args[1..] {
            match arg.parse::<usize>() {
                Ok(number) if (1..=catalog.len()).contains(&number) => {
                    picked.push(catalog[number - 1]);
                }
                _ => {
                    println!("基因序号要在 1~{} 之间：{arg}", catalog.len());
                    return;
                }
            }
        }
        if picked.is_empty() {
            println!("至少选 1 个基因，例：n b 2 3（输入 g 查看基因表）");
            return;
        }

        let number = self.designs.len() + 1;
        let id = format!("strain-{number}");
        let gene_names: Vec<&str> = picked.iter().map(|gene| gene.name_zh).collect();
        let name = format!(
            "{}·{}",
            genes::chassis(category).name_zh,
            gene_names.join("+")
        );
        let gene_ids: Vec<&str> = picked.iter().map(|gene| gene.id).collect();
        let spec = match genes::assemble_strain(&id, &name, category, &gene_ids) {
            Ok(spec) => spec,
            Err(reason) => {
                println!("组装失败：{reason}");
                return;
            }
        };

        let (viable, overload) = self.engine.validate_strain_budget(&spec);
        println!("设计 #{number}：{name}");
        println!(
            "  能力：{} | 增殖率 {:.2} | 抗辐射 {:.0} | 耐温 {:.0}~{:.0}°C | 变异风险 {:.2}",
            abilities_zh(&spec),
            spec.growth_rate,
            spec.radiation_resist,
            spec.temp_min,
            spec.temp_max,
            spec.mutation_risk
        );
        if viable {
            println!(
                "  ATP 能耗 {:.1} / 预算 {:.0}：收支平衡，可存活",
                spec.atp_cost,
                ecology::ATP_BUDGET
            );
        } else {
            println!(
                "  ATP 能耗 {:.1} / 预算 {:.0}：超支 {:.0}%，落地后会在 1~2 年内饿死（仍可发射）",
                spec.atp_cost,
                ecology::ATP_BUDGET,
                overload * 100.0
            );
        }
        self.designs.push(Design {
            spec,
            stock: 0.0,
            launched: false,
            awaiting_landing: false,
            patches: Vec::new(),
        });
    }

    fn launch(&mut self, args: &[&str]) {
        if self.game_over() {
            println!("本局 {MVP_TOTAL_TURNS} 年已结束，输入 r 重开。");
            return;
        }
        let Some(index) = self.design_index(args.first()) else {
            println!("用法：l <设计#> [p|a] [次数]，例：l 1 a 3（先用 n 组装设计）");
            return;
        };
        let (tier, tier_zh) = match args.get(1).copied() {
            None | Some("a") => (PayloadTier::Ark, "方舟"),
            Some("p") => (PayloadTier::Probe, "探针"),
            Some(other) => {
                println!("载荷只能是 p（探针）或 a（方舟）：{other}");
                return;
            }
        };
        let count = match args.get(2).map(|text| text.parse::<u32>()) {
            None => 1,
            Some(Ok(count)) if (1..=MAX_LAUNCHES_PER_COMMAND).contains(&count) => count,
            Some(_) => {
                println!("次数要在 1~{MAX_LAUNCHES_PER_COMMAND} 之间");
                return;
            }
        };

        let design = &mut self.designs[index];
        for _ in 0..count {
            self.engine.deploy_strain(design.spec.clone(), tier);
        }
        design.launched = true;
        design.awaiting_landing = true;
        println!(
            "已发射 {tier_zh} ×{count} → 设计 #{}（{}）；着陆结果随下一年战报公布",
            index + 1,
            design.spec.name
        );
    }

    fn queue_patch(&mut self, args: &[&str]) {
        let Some(index) = self.design_index(args.first()) else {
            println!("用法：x <设计#> [字段=增量...]，例：x 1 tmin=-20 atp=1.5");
            return;
        };
        if self.designs[index].stock <= 0.0 {
            println!(
                "设计 #{} 目前不在轨：补丁只能打给已着陆且存活的菌株（先发射并推进一年）",
                index + 1
            );
            return;
        }
        let target = self.designs[index].spec.id.clone();
        let patch = if args.len() == 1 {
            demo_patch(&target)
        } else {
            match custom_patch(&target, &args[1..]) {
                Ok(patch) => patch,
                Err(reason) => {
                    println!("{reason}");
                    return;
                }
            }
        };
        let design = &mut self.designs[index];
        println!(
            "已排队补丁「{}」→ 设计 #{}（{}）：{}；下一年结算时经 step_turn(external_patches) 生效",
            patch.trait_name_zh,
            index + 1,
            design.spec.name,
            modifiers_zh(&patch.modifiers)
        );
        design.patches.push(patch.trait_name_zh.clone());
        // 体验台自己的副本同步修正，状态面板才能显示补丁后的数值（引擎里的菌株在结算时才改）。
        mirror_patch(&mut design.spec, &patch.modifiers);
        self.queued_patches.push(patch);
    }

    fn advance(&mut self, years: u32) {
        for _ in 0..years {
            if self.game_over() {
                println!("本局 {MVP_TOTAL_TURNS} 年已结束：输入 h / c 复盘，r 重开。");
                return;
            }
            let patches = std::mem::take(&mut self.queued_patches);
            let (planet, delta, events) = self
                .engine
                .step_turn((!patches.is_empty()).then_some(patches));
            self.record_year(planet, &delta, &events);
        }
    }

    fn record_year(&mut self, planet: PlanetSnapshot, delta: &PlanetDelta, events: &[WorldEvent]) {
        for design in &mut self.designs {
            design.awaiting_landing = false;
        }
        for change in &delta.strain_biomass {
            if let Some(design) = self
                .designs
                .iter_mut()
                .find(|design| design.spec.id == change.strain_id)
            {
                design.stock = change.after;
            }
        }
        self.print_year_report(&planet, delta, events);
        self.history.push(YearRecord {
            year: delta.turn,
            planet: planet.clone(),
            strain_total: delta
                .strain_biomass
                .iter()
                .fold(0.0, |total, change| total + change.after),
        });
        self.planet = planet;

        if self.won_at.is_none() && self.planet.habitability >= HABITABILITY_WIN_THRESHOLD {
            self.won_at = Some(delta.turn);
            println!(
                "  ★ 胜利：第 {} 年宜居指数达到 {:.0}（胜利线 {HABITABILITY_WIN_THRESHOLD:.0}）。\
                 可以继续推进到第 {MVP_TOTAL_TURNS} 年，或输入 r 重开。",
                delta.turn, self.planet.habitability
            );
        }
        if self.game_over() {
            self.print_verdict();
        }
    }

    fn print_year_report(
        &self,
        planet: &PlanetSnapshot,
        delta: &PlanetDelta,
        events: &[WorldEvent],
    ) {
        println!(
            "【第 {:>2} 年】温度 {:.1}°C ({:+.1}) | 氧气 {:.1}% ({:+.1}) | 甲烷 {:.1}% ({:+.1}) | \
             毒素 {:.0} | 辐射 {:.0} | 土壤 {:.0} | 本土 {:.0} | 宜居 {:.0}",
            delta.turn,
            planet.temp_c,
            delta.temp_c,
            planet.o2_pct,
            delta.o2_pct,
            planet.ch4_pct,
            delta.ch4_pct,
            planet.toxin_idx,
            planet.radiation_idx,
            planet.soil_fertility,
            planet.native_biomass,
            planet.habitability
        );
        if !delta.strain_biomass.is_empty() {
            let stocks: Vec<String> = delta
                .strain_biomass
                .iter()
                .map(|change| {
                    format!(
                        "{} {:.1}→{:.1}",
                        self.design_label(&change.strain_id),
                        change.before,
                        change.after
                    )
                })
                .collect();
            println!("    菌群存量：{}", stocks.join("；"));
        }
        for event in events {
            println!("    ▸ {}", event.display_zh);
        }
    }

    /// 菌株在战报里的短标签：`#设计序号`。
    fn design_label(&self, strain_id: &str) -> String {
        self.designs
            .iter()
            .position(|design| design.spec.id == strain_id)
            .map_or_else(|| strain_id.to_owned(), |index| format!("#{}", index + 1))
    }

    fn print_verdict(&self) {
        let best = self
            .history
            .iter()
            .map(|record| record.planet.habitability)
            .fold(0.0, f64::max);
        let last = self.planet.habitability;
        println!("══ {MVP_TOTAL_TURNS} 年期满 ══");
        match self.won_at {
            Some(year) => println!(
                "  结局：改造成功。第 {year} 年越过胜利线 {HABITABILITY_WIN_THRESHOLD:.0}，最终宜居指数 {last:.0}。"
            ),
            None if self.planet.temp_c <= atmosphere::ICEBALL_TEMP_C => println!(
                "  结局：冰球。地表均温 {:.1}°C，最终宜居指数 {last:.0}\
                 （最高到过 {best:.0}，胜利线 {HABITABILITY_WIN_THRESHOLD:.0}）。",
                self.planet.temp_c
            ),
            None => println!(
                "  结局：改造未完成。最终宜居指数 {last:.0}\
                 （最高到过 {best:.0}，胜利线 {HABITABILITY_WIN_THRESHOLD:.0}）。"
            ),
        }
        println!(
            "  输入 h / c 复盘，r 重开，p <1-{}> 跑预设脚本。",
            PRESETS.len()
        );
    }

    fn print_status(&self) {
        let planet = &self.planet;
        if self.game_over() {
            println!(
                "━━ 锈铁荒漠 Rust-1 · {MVP_TOTAL_TURNS} 年已结束 · 种子 {} ━━",
                self.seed
            );
        } else {
            println!(
                "━━ 锈铁荒漠 Rust-1 · 第 {} 年初（共 {MVP_TOTAL_TURNS} 年）· 种子 {} ━━",
                planet.turn, self.seed
            );
        }
        println!(
            "  地表均温 {:.1}°C | 氧气 {:.1}% | 甲烷 {:.1}% | 本土菌群 {:.0}",
            planet.temp_c, planet.o2_pct, planet.ch4_pct, planet.native_biomass
        );
        println!(
            "  宜居指数 {:.1} / 100（胜利线 {HABITABILITY_WIN_THRESHOLD:.0}）= 五项得分之和（区间内满分，区间外按距离扣分）：",
            planet.habitability
        );
        for item in planet::habitability_checklist(planet) {
            println!(
                "    [{}] {} {} 当前 {:>6.1}   {:>4.1} / {:.0}",
                if item.met { "x" } else { " " },
                item.name_zh,
                pad_right(item.target_zh, 8),
                item.value,
                item.score(),
                item.weight
            );
        }
        if self.designs.is_empty() {
            println!("  还没有菌株设计：g 看基因表，n 组装，l 发射。");
            return;
        }
        println!("  菌株设计：");
        for (index, design) in self.designs.iter().enumerate() {
            let orbit = if design.awaiting_landing {
                "已发射，着陆结果见下一年战报".to_owned()
            } else if design.stock > 0.0 {
                format!("在轨菌量 {:.1}", design.stock)
            } else if design.launched {
                "在轨菌量 0（未送达或已灭绝）".to_owned()
            } else {
                "未发射".to_owned()
            };
            println!(
                "    #{} {} | {} | ATP {:.1}/{:.0} | {orbit}{}",
                index + 1,
                design.spec.name,
                abilities_zh(&design.spec),
                design.spec.atp_cost,
                ecology::ATP_BUDGET,
                if design.patches.is_empty() {
                    String::new()
                } else {
                    format!(" | 补丁：{}", design.patches.join("、"))
                }
            );
        }
    }

    fn print_history(&self) {
        println!("   年 |   温度 | 氧气% | 甲烷% | 毒素 | 辐射 | 土壤 | 本土 |  菌群 | 宜居");
        let mut frozen = false;
        for record in &self.history {
            let planet = &record.planet;
            let is_iceball = planet.temp_c <= atmosphere::ICEBALL_TEMP_C;
            let note = if record.year == 0 {
                "  ← 开局"
            } else if self.won_at == Some(record.year) {
                "  ← 胜利"
            } else if is_iceball && !frozen {
                "  ← 冰球"
            } else {
                ""
            };
            frozen = is_iceball;
            println!(
                "  {:>3} | {:>6.1} | {:>5.1} | {:>5.1} | {:>4.0} | {:>4.0} | {:>4.0} | {:>4.0} | {:>5.0} | {:>4.0}{note}",
                record.year,
                planet.temp_c,
                planet.o2_pct,
                planet.ch4_pct,
                planet.toxin_idx,
                planet.radiation_idx,
                planet.soil_fertility,
                planet.native_biomass,
                record.strain_total,
                planet.habitability
            );
        }
    }

    fn print_curves(&self) {
        let series =
            |pick: fn(&YearRecord) -> f64| -> Vec<f64> { self.history.iter().map(pick).collect() };
        println!("逐年曲线（横轴：年，第 0 年 = 开局）");
        print_chart("地表均温 °C", &series(|record| record.planet.temp_c));
        print_chart("氧气 %", &series(|record| record.planet.o2_pct));
        print_chart("甲烷 %", &series(|record| record.planet.ch4_pct));
        print_chart(
            "菌群存量（各菌株合计）",
            &series(|record| record.strain_total),
        );
        print_chart(
            "本土生态（本土菌群生物量）",
            &series(|record| record.planet.native_biomass),
        );
        print_chart("宜居指数", &series(|record| record.planet.habitability));
    }

    fn run_preset(&mut self, args: &[&str]) {
        let preset = args
            .first()
            .and_then(|text| text.parse::<usize>().ok())
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| PRESETS.get(index));
        let Some(preset) = preset else {
            println!("用法：p <1-{}>", PRESETS.len());
            for (index, preset) in PRESETS.iter().enumerate() {
                println!("  {} {}：{}", index + 1, preset.name, preset.expect);
            }
            return;
        };
        *self = Self::new(self.seed);
        println!(
            "▶ 预设脚本「{}」：{} · 种子 {}",
            preset.name, preset.expect, self.seed
        );
        for command in preset.commands {
            println!("脚本> {command}");
            self.execute(command);
        }
    }

    fn restart(&mut self, args: &[&str]) {
        let seed = match args.first().map(|text| text.parse::<u64>()) {
            None => self.seed,
            Some(Ok(seed)) => seed,
            Some(Err(_)) => {
                println!("种子要是非负整数，例：r 12345");
                return;
            }
        };
        *self = Self::new(seed);
        println!("已重开。");
        self.print_status();
    }
}

fn parse_category(letter: &str) -> Option<StrainCategory> {
    match letter {
        "b" => Some(StrainCategory::Bacteria),
        "f" => Some(StrainCategory::Fungi),
        "v" => Some(StrainCategory::Virus),
        _ => None,
    }
}

/// 菌株对星球起作用的能力清单。
fn abilities_zh(spec: &StrainSpec) -> String {
    let mut abilities = Vec::new();
    if spec.o2_delta > 0.0 {
        abilities.push(format!("产氧 {:.1}", spec.o2_delta));
    }
    if spec.ch4_delta > 0.0 {
        abilities.push(format!("产甲烷 {:.1}", spec.ch4_delta));
    }
    if spec.toxin_clear_rate > 0.0 {
        abilities.push(format!("降毒 {:.1}", spec.toxin_clear_rate));
    }
    let soil = genes::soil_build_rate(spec);
    if soil > 0.0 {
        abilities.push(format!("造土 {soil:.1}"));
    }
    let suppress = genes::native_suppress_rate(spec);
    if suppress > 0.0 {
        abilities.push(format!("压制本土菌 {suppress:.1}"));
    }
    if abilities.is_empty() {
        "无（只影响自身存活）".to_owned()
    } else {
        abilities.join("、")
    }
}

/// 默认的演示补丁：`x <设计#>` 不带字段时使用。阶段二起，补丁由 `bio_ai` 生成。
fn demo_patch(target_strain_id: &str) -> StrainPatch {
    StrainPatch {
        target_strain_id: target_strain_id.to_owned(),
        trait_name_zh: DEMO_PATCH_NAME.to_owned(),
        mechanism_zh: "低温下进入休眠并形成保护壳，耐温下限再降 15°C".to_owned(),
        hidden_side_effect_zh: "休眠壳持续消耗能量，能耗升高、增殖变慢".to_owned(),
        fact_en: "gained a cold-dormancy shell that lowers its minimum survivable temperature \
                  by 15 C at the price of extra ATP cost and slower growth."
            .to_owned(),
        modifiers: StrainModifiers {
            temp_min: -15.0,
            atp_cost: 1.0,
            growth_rate: -0.05,
            ..StrainModifiers::default()
        },
    }
}

/// 解析 `字段=增量` 列表，生成玩家手写的补丁。
fn custom_patch(target_strain_id: &str, fields: &[&str]) -> Result<StrainPatch, String> {
    let mut modifiers = StrainModifiers::default();
    for field in fields {
        let Some((name, value)) = field.split_once('=') else {
            return Err(format!("补丁字段格式是 字段=增量：{field}"));
        };
        let value: f64 = value
            .parse()
            .map_err(|_| format!("增量要是数字：{field}"))?;
        let slot = match name {
            "atp" => &mut modifiers.atp_cost,
            "growth" => &mut modifiers.growth_rate,
            "o2" => &mut modifiers.o2_delta,
            "ch4" => &mut modifiers.ch4_delta,
            "toxin" => &mut modifiers.toxin_clear_rate,
            "rad" => &mut modifiers.radiation_resist,
            "tmin" => &mut modifiers.temp_min,
            "tmax" => &mut modifiers.temp_max,
            "mut" => &mut modifiers.mutation_risk,
            other => {
                return Err(format!(
                    "未知字段：{other}（可用 atp growth o2 ch4 toxin rad tmin tmax mut）"
                ));
            }
        };
        *slot += value;
    }
    let summary = modifiers_zh(&modifiers);
    Ok(StrainPatch {
        target_strain_id: target_strain_id.to_owned(),
        trait_name_zh: "手工补丁".to_owned(),
        mechanism_zh: summary.clone(),
        hidden_side_effect_zh: String::new(),
        fact_en: format!(
            "received a hand-written patch ({fields})",
            fields = fields.join(" ")
        ),
        modifiers,
    })
}

/// 补丁属性修正的中文摘要。
fn modifiers_zh(modifiers: &StrainModifiers) -> String {
    let entries = [
        ("ATP", modifiers.atp_cost),
        ("增殖率", modifiers.growth_rate),
        ("产氧", modifiers.o2_delta),
        ("产甲烷", modifiers.ch4_delta),
        ("降毒", modifiers.toxin_clear_rate),
        ("抗辐射", modifiers.radiation_resist),
        ("耐温下限", modifiers.temp_min),
        ("耐温上限", modifiers.temp_max),
        ("变异风险", modifiers.mutation_risk),
    ];
    let parts: Vec<String> = entries
        .iter()
        .filter(|(_, value)| *value != 0.0)
        .map(|(name, value)| format!("{name} {value:+}"))
        .collect();
    if parts.is_empty() {
        "无属性修正".to_owned()
    } else {
        parts.join("，")
    }
}

/// 把补丁修正同步到体验台的菌株副本（钳制规则与引擎一致）。
fn mirror_patch(spec: &mut StrainSpec, modifiers: &StrainModifiers) {
    spec.atp_cost = (spec.atp_cost + modifiers.atp_cost).max(0.0);
    spec.growth_rate = (spec.growth_rate + modifiers.growth_rate).max(0.0);
    spec.o2_delta += modifiers.o2_delta;
    spec.ch4_delta += modifiers.ch4_delta;
    spec.toxin_clear_rate = (spec.toxin_clear_rate + modifiers.toxin_clear_rate).max(0.0);
    spec.radiation_resist = (spec.radiation_resist + modifiers.radiation_resist).clamp(0.0, 100.0);
    spec.temp_min += modifiers.temp_min;
    spec.temp_max = (spec.temp_max + modifiers.temp_max).max(spec.temp_min);
    spec.mutation_risk = (spec.mutation_risk + modifiers.mutation_risk).clamp(0.0, 1.0);
}

fn print_help() {
    println!("命令：");
    println!("  g                       查看 18 个预设基因");
    println!("  n <b|f|v> <基因序号...>  组装菌株设计（b 细菌 / f 真菌 / v 病毒），例：n b 2 3");
    println!(
        "  l <设计#> [p|a] [次数]   发射。p 探针：菌量 5，20% 坠毁；a 方舟：菌量 20。默认方舟 1 次，例：l 1 a 3"
    );
    println!(
        "  x <设计#> [字段=增量...]  给在轨菌株排队一个外部补丁（替代阶段二 bio_ai 的输出）。\
         字段：atp growth o2 ch4 toxin rad tmin tmax mut，例：x 1 tmin=-20 atp=1.5；不带字段则用演示补丁「{DEMO_PATCH_NAME}」"
    );
    println!("  回车 / t <年数>         推进 1 年 / 连续推进");
    println!("  s / h / c               状态面板 / 逐年数据表 / ASCII 曲线");
    println!(
        "  p <1-{}>                 跑预设脚本（会先重开）；不带序号则列出脚本",
        PRESETS.len()
    );
    println!("  r [种子]                重开，可换随机种子");
    println!("  ? / q                   帮助 / 退出");
    println!("规则：");
    println!(
        "  · 温度 = 基准温度 + k1·ln(1+甲烷) + k2·CO2 - 冰盖反照率。甲烷越多越暖；冰盖随降温扩张，放大降温。"
    );
    println!(
        "  · 氧气会烧掉甲烷（CH4 + 2O2 → CO2 + 2H2O）。没有产甲烷菌补充时，产氧 = 温室崩塌 = 冰球。"
    );
    println!("  · 氧气形成臭氧层，地表辐射随氧气升高而下降。本土菌群是厌氧菌，氧气越多越难存活。");
    println!(
        "  · 菌群增殖 = 增殖率 × 温度适应度 × 辐射适应度 × (1 - ATP 过载) × (1 - 菌量/100) - 本土菌竞争 - 环境胁迫。"
    );
    println!(
        "  · ATP 能耗超过预算 {:.0} 会入不敷出：一年经历 {} 代，每代只剩 预算/能耗 的比例。",
        ecology::ATP_BUDGET,
        ecology::GENERATIONS_PER_YEAR
    );
    println!(
        "  · 真菌抢不过本土菌：本土菌群高于 {:.1} 时，不带抗生素的真菌净减少。病毒靠宿主（本土菌 + 己方细菌、真菌）增殖。",
        ecology::fungi_foothold_natives()
    );
    println!(
        "  · 宜居指数 = 温度 30 + 氧气 30 + 毒素 15 + 辐射 10 + 土壤 15，区间外按距离扣分，≥ 80 胜利。"
    );
}

fn print_genes() {
    for base in &genes::CHASSIS {
        println!(
            "【{}】{} · 底盘 ATP {:.1}，增殖率 {:.2}，变异风险 {:.2}",
            base.name_zh, base.role_zh, base.atp_cost, base.growth_rate, base.mutation_risk
        );
        for (index, gene) in genes::genes_of(base.category).iter().enumerate() {
            println!(
                "  {} {} ATP {:.1}  {}",
                index + 1,
                pad_right(gene.name_zh, 24),
                gene.atp_cost,
                gene.effect_zh
            );
        }
    }
    println!(
        "所有底盘：抗辐射 80，耐温 -60~45°C。单株 ATP 预算 {:.0}（底盘 + 所选基因之和不能超过）。",
        ecology::ATP_BUDGET
    );
}

/// 画一条 ASCII 曲线：纵轴是数值，横轴每年占两列。
fn print_chart(title: &str, values: &[f64]) {
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = max - min;
    let rows = if span > 0.0 { CHART_ROWS } else { 1 };
    let row_of = |value: f64| -> usize {
        if span > 0.0 {
            ((value - min) / span * (rows - 1) as f64).round() as usize
        } else {
            0
        }
    };

    println!("  {title}（最低 {min:.1}，最高 {max:.1}）");
    for row in (0..rows).rev() {
        let level = if span > 0.0 {
            min + span * row as f64 / (rows - 1) as f64
        } else {
            min
        };
        let marks: String = values
            .iter()
            .map(|&value| if row_of(value) == row { "* " } else { "  " })
            .collect();
        println!("  {level:>7.1} |{}", marks.trim_end());
    }
    println!("          +{}", "-".repeat(values.len() * 2));

    let mut ticks = vec![b' '; values.len() * 2 + 2];
    for year in (0..values.len()).step_by(5) {
        let label = year.to_string();
        ticks[year * 2..year * 2 + label.len()].copy_from_slice(label.as_bytes());
    }
    println!("           {}", String::from_utf8_lossy(&ticks).trim_end());
}

/// 按终端显示宽度右侧补空格：中日韩字符占两列。
fn pad_right(text: &str, width: usize) -> String {
    let shown: usize = text.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum();
    format!("{text}{}", " ".repeat(width.saturating_sub(shown)))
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

fn main() {
    let seed = match std::env::args().nth(1).map(|text| text.parse::<u64>()) {
        None => DEFAULT_SEED,
        Some(Ok(seed)) => seed,
        Some(Err(_)) => {
            eprintln!("用法：play_eco_sim [随机种子]（非负整数）");
            std::process::exit(2);
        }
    };
    let mut session = Session::new(seed);
    println!("《创世菌株》阶段一体验台 · 行星生态沙盒（零 AI、零资金限制、火箭免费无限发射）");
    println!(
        "目标：{MVP_TOTAL_TURNS} 年内把宜居指数做到 {HABITABILITY_WIN_THRESHOLD:.0}。\
         输入 ? 看命令和规则，p 看预设脚本。"
    );
    session.print_status();

    let stdin = io::stdin();
    let echo_input = !stdin.is_terminal();
    let mut line = String::new();
    loop {
        print!("{} ", session.prompt());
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
        if !session.execute(command) {
            break;
        }
    }
}
