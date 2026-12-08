//! 双屏的各个版块。全部只读 `GameView` / `TurnReport`：屏幕上的每一个数、每一句话都来自编排器接口。

use contracts::{
    CrisisContext, EarthSnapshot, GamePhase, GameView, HABITABILITY_WIN_THRESHOLD,
    HabitabilityCheck, MVP_TOTAL_TURNS, ObservatoryView, PlanetDelta, PlanetLook, PlanetSnapshot,
    SourceModule, StrainPatch, StrainSpec, TurnReport,
};

use crate::labels;
use crate::screen::{
    PANEL_WIDTH, bar, bar_with_mark, heading, pad_left, pad_right, signed, sparkline, wrap,
};

/// 显示选项。
#[derive(Debug, Clone, Copy)]
pub struct Style {
    /// 状态球上色（只在终端里）。
    pub color: bool,
    /// 后台调试明细：Jev 原始分、英文事实。默认关。
    pub verbose: bool,
}

/// 进入“大事”栏的事件记忆权重下限：例行账目和舆论定调不进。
const HEADLINE_EVENT_WEIGHT: f64 = 0.5;

fn wrapped(first: &str, rest: &str, text: &str) -> Vec<String> {
    wrap(first, rest, text, PANEL_WIDTH)
}

// ───────────────────────── 左屏：外星观测站 ─────────────────────────

/// 左屏当前的样子。`reports` 是到目前为止的逐年战报。
pub fn observatory(view: &GameView, reports: &[TurnReport], style: Style) -> Vec<String> {
    let obs = &view.observatory;
    let last = reports.last();
    let mut lines = vec![heading("左屏 · 外星观测站 · 锈铁荒漠 Rust-1")];
    lines.extend(planet_block(
        &obs.planet,
        &obs.habitability_items,
        last.map(|report| &report.planet_delta),
        obs.look,
        Some(obs.iceball_temp_c),
        style,
    ));
    lines.extend(curves_block(reports));
    if let Some(report) = last {
        lines.extend(observations_block(report, style));
    }
    lines.extend(strains_block(
        &obs.strains,
        last.map(|report| &report.planet_delta),
        &obs.pending_patches,
    ));
    lines.extend(workshop_block(obs));
    lines.extend(launchpad_block(obs));
    lines
}

/// 回放用的左屏：某一年结算完的样子。
pub fn observatory_of_year(report: &TurnReport, style: Style) -> Vec<String> {
    let mut lines = vec![heading(&format!(
        "左屏 · 外星观测站 · 第 {} 回合结算后",
        report.turn
    ))];
    lines.extend(planet_block(
        &report.planet,
        &report.habitability_items,
        Some(&report.planet_delta),
        report.planet_look,
        None,
        style,
    ));
    lines.extend(observations_block(report, style));
    let pending: &[StrainPatch] = report
        .mutation
        .as_ref()
        .map_or(&[], |mutation| mutation.patches.as_slice());
    lines.extend(strains_block(
        &report.strains,
        Some(&report.planet_delta),
        pending,
    ));
    lines
}

/// 读数的写法：温度带 °C，氧气带 %，其余是 0-100 的指数。
fn reading_zh(name_zh: &str, value: f64) -> String {
    match name_zh {
        "温度" => format!("{value:.1}°C"),
        // 气体读数和地球那边的新闻、承诺核对一样写到两位小数（氧气从 0.20% 起步）。
        "氧气" => format!("{value:.2}%"),
        _ => format!("{value:.1}"),
    }
}

fn planet_block(
    planet: &PlanetSnapshot,
    items: &[HabitabilityCheck],
    delta: Option<&PlanetDelta>,
    look: PlanetLook,
    iceball_temp_c: Option<f64>,
    style: Style,
) -> Vec<String> {
    let (color_zh, note_zh) = labels::look_zh(look);
    let ball = if style.color {
        format!("{}●{}", labels::look_ansi(look), labels::ANSI_RESET)
    } else {
        "●".to_owned()
    };
    let mut lines = vec![format!(" 状态球 {ball} {color_zh} · {note_zh}")];

    let change = delta.map_or_else(String::new, |delta| {
        format!("  本回合 {}", signed(delta.habitability, 1))
    });
    lines.push(format!(
        " 宜居指数 {:>4.1} / {:.0} {}{change}",
        planet.habitability,
        HABITABILITY_WIN_THRESHOLD,
        bar_with_mark(planet.habitability, 100.0, 25, HABITABILITY_WIN_THRESHOLD),
    ));

    // 五项明细按契约约定的顺序给出：温度、氧气、毒素、辐射、土壤。
    let changes: Option<[f64; 5]> = delta.map(|delta| {
        [
            delta.temp_c,
            delta.o2_pct,
            delta.toxin_idx,
            delta.radiation_idx,
            delta.soil_fertility,
        ]
    });
    lines.push(format!(
        " {}{}{}  {}{}",
        pad_right("项目", 6),
        pad_left("读数", 9),
        pad_left("本回合", 9),
        pad_right("达标线", 10),
        "得分"
    ));
    for (index, item) in items.iter().enumerate() {
        let decimals = if item.name_zh == "氧气" { 2 } else { 1 };
        let change = changes
            .filter(|_| items.len() == 5)
            .map_or_else(|| "—".to_owned(), |changes| signed(changes[index], decimals));
        lines.push(format!(
            " {}{}{}  {}{} {:>4.1} / {:.0}",
            pad_right(&item.name_zh, 6),
            pad_left(&reading_zh(&item.name_zh, item.value), 9),
            pad_left(&change, 9),
            pad_right(&item.target_zh, 10),
            if item.met { "✓" } else { "✗" },
            item.score,
            item.weight,
        ));
    }

    let change_of = |pick: fn(&PlanetDelta) -> f64, decimals: usize| {
        delta.map_or_else(String::new, |delta| {
            format!("（{}）", signed(pick(delta), decimals))
        })
    };
    let mut others = format!(
        " 甲烷 {:.2}%{} · 本土菌群 {:.1}{}",
        planet.ch4_pct,
        change_of(|delta| delta.ch4_pct, 2),
        planet.native_biomass,
        change_of(|delta| delta.native_biomass, 1),
    );
    if let Some(iceball) = iceball_temp_c {
        others.push_str(&format!(" · 冰球线 {iceball:.0}°C"));
        if planet.temp_c <= iceball {
            others.push_str("（已跌破）");
        }
    }
    lines.push(others);
    lines
}

/// 曲线图里的一条线。
struct Curve {
    name: &'static str,
    pick: fn(&PlanetSnapshot) -> f64,
    delta: fn(&PlanetDelta) -> f64,
    /// 纵轴的两端。
    floor: f64,
    ceiling: f64,
    unit: &'static str,
    decimals: usize,
}

const CURVES: [Curve; 4] = [
    Curve {
        name: "气温",
        pick: |planet| planet.temp_c,
        delta: |delta| delta.temp_c,
        floor: -90.0,
        ceiling: 30.0,
        unit: "°C",
        decimals: 1,
    },
    Curve {
        name: "氧气",
        pick: |planet| planet.o2_pct,
        delta: |delta| delta.o2_pct,
        floor: 0.0,
        ceiling: 24.0,
        unit: "%",
        decimals: 2,
    },
    Curve {
        name: "甲烷",
        pick: |planet| planet.ch4_pct,
        delta: |delta| delta.ch4_pct,
        floor: 0.0,
        ceiling: 40.0,
        unit: "%",
        decimals: 2,
    },
    Curve {
        name: "宜居",
        pick: |planet| planet.habitability,
        delta: |delta| delta.habitability,
        floor: 0.0,
        ceiling: 100.0,
        unit: "",
        decimals: 1,
    },
];

fn curves_block(reports: &[TurnReport]) -> Vec<String> {
    let Some(first) = reports.first() else {
        return Vec::new();
    };
    let mut lines = vec![format!(" 曲线（开局 → 第 {} 回合）", reports.len())];
    for curve in &CURVES {
        // 开局的读数 = 第一回合结算后的读数 − 第一回合的变化量。
        let from = (curve.pick)(&first.planet) - (curve.delta)(&first.planet_delta);
        let values: Vec<f64> = std::iter::once(from)
            .chain(reports.iter().map(|report| (curve.pick)(&report.planet)))
            .collect();
        let to = values.last().copied().unwrap_or(from);
        let decimals = curve.decimals;
        lines.push(format!(
            " {} {}  {from:.decimals$} → {to:.decimals$}{}",
            curve.name,
            sparkline(&values, curve.floor, curve.ceiling),
            curve.unit,
        ));
    }
    lines
}

/// 这一年左屏上发生的事：发射与着陆、大气、菌群、突变。地球端的事件归右屏。
fn observations_block(report: &TurnReport, style: Style) -> Vec<String> {
    let mut lines = vec![format!(" 第 {} 回合的观测", report.turn)];
    let before = lines.len();
    for event in &report.events {
        let shown = match event.source_module {
            SourceModule::EcoSim | SourceModule::BioAi => true,
            // 编排器的事件里，发射归左屏；结局另有横幅。
            SourceModule::Orchestrator => {
                event.display_zh.starts_with("发射") || event.display_zh.starts_with("按 ApexVC")
            }
            SourceModule::EarthAi => false,
        };
        if shown {
            lines.extend(wrapped(" · ", "   ", &event.display_zh));
            if style.verbose {
                lines.extend(wrapped("   EN ", "      ", &event.fact_en));
            }
        }
    }
    if lines.len() == before {
        lines.push(" · （没有值得一提的事）".to_owned());
    }
    lines
}

fn strains_block(
    strains: &[StrainSpec],
    delta: Option<&PlanetDelta>,
    pending: &[StrainPatch],
) -> Vec<String> {
    if strains.is_empty() {
        return vec![" 在轨菌株：还没有工程菌落地".to_owned()];
    }
    let mut lines = vec![" 在轨菌株".to_owned()];
    for strain in strains {
        lines.extend(wrapped(
            " ",
            "   ",
            &format!("{} {}", strain.id, strain.name),
        ));
        let change = delta
            .and_then(|delta| {
                delta
                    .strain_biomass
                    .iter()
                    .find(|change| change.strain_id == strain.id)
            })
            .map_or_else(String::new, |change| {
                format!("（{}）", signed(change.after - change.before, 1))
            });
        let stock = if strain.biomass > 0.0 {
            format!(
                "菌量 {:>5.1} {}{change}",
                strain.biomass,
                bar(strain.biomass, 100.0, 10)
            )
        } else {
            "已灭绝".to_owned()
        };
        lines.extend(wrapped(
            "   ",
            "   ",
            &format!(
                "{stock} · ATP {} · {}",
                labels::trim_number(strain.atp_cost, 1),
                labels::traits_zh(strain)
            ),
        ));
        for patch in pending
            .iter()
            .filter(|patch| patch.target_strain_id == strain.id)
        {
            lines.extend(wrapped(
                "   ▲ ",
                "     ",
                &format!(
                    "下回合生效的突变「{}」：{}",
                    patch.trait_name_zh,
                    labels::modifiers_zh(&patch.modifiers)
                ),
            ));
        }
    }
    lines
}

fn workshop_block(obs: &ObservatoryView) -> Vec<String> {
    let budget = labels::trim_number(obs.atp_budget, 1);
    if obs.designs.is_empty() {
        return vec![format!(
            " 基因工坊：还没有图纸（ATP 预算 {budget}；g 看基因目录，n b 2 3 组装一株细菌）"
        )];
    }
    let mut lines = vec![format!(
        " 基因工坊（ATP 预算 {budget} · g 基因目录 · n 组装 · x 魔改）"
    )];
    for (index, design) in obs.designs.iter().enumerate() {
        let origin = design
            .base_design_id
            .as_ref()
            .map_or_else(String::new, |base| format!("（魔改自 {base}）"));
        lines.extend(wrapped(
            " ",
            "    ",
            &format!(
                "#{} {} {}{origin}",
                index + 1,
                design.strain.id,
                design.strain.name
            ),
        ));
        let budget_note = if design.viable {
            String::new()
        } else {
            format!(
                " 超支，落地会饿死（过载 {}）",
                labels::trim_number(design.atp_overload, 2)
            )
        };
        let launched = if design.launches == 0 {
            "未发射".to_owned()
        } else {
            format!("已发射 {} 发", design.launches)
        };
        lines.push(format!(
            "    ATP {} / {budget} {}{budget_note} · {launched}",
            labels::trim_number(design.strain.atp_cost, 1),
            bar(design.strain.atp_cost, obs.atp_budget, 10),
        ));
    }
    lines
}

fn launchpad_block(obs: &ObservatoryView) -> Vec<String> {
    let mut lines = vec![
        " 发射场（l <图纸#> [p|a] [发数]）".to_owned(),
        format!(
            "   探针 {:.0} M$：便宜但易损 · 方舟 {:.0} M$：贵，带营养基质",
            obs.probe_fee_musd, obs.ark_fee_musd
        ),
    ];
    if !obs.launches_this_turn.is_empty() {
        let launched: Vec<String> = obs
            .launches_this_turn
            .iter()
            .map(|launch| {
                format!(
                    "{} {}",
                    labels::tier_zh(launch.payload_tier),
                    launch.design_id
                )
            })
            .collect();
        lines.extend(wrapped(
            " ",
            "   ",
            &format!("本回合已发射（结算时着陆）：{}", launched.join(" · ")),
        ));
    }
    if let Some(rider) = &obs.commercial_rider_zh {
        lines.extend(wrapped(
            " ▲ ",
            "   ",
            &format!("ApexVC 的条件：下一发火箭要捎上参股公司的商业菌株「{rider}」"),
        ));
    }
    lines
}

// ───────────────────────── 右屏：地球指挥部 ─────────────────────────

/// 右屏当前的样子。
pub fn headquarters(view: &GameView, reports: &[TurnReport], style: Style) -> Vec<String> {
    let hq = &view.headquarters;
    let last = reports.last();
    let mut lines = vec![heading("右屏 · 地球指挥部")];
    lines.extend(ledger_block(&hq.earth, last));
    for (name, streak) in [
        ("公众热度", hq.hype_collapse_streak),
        ("政府信任", hq.gov_collapse_streak),
    ] {
        if streak > 0 {
            lines.extend(wrapped(
                " ▲ ",
                "   ",
                &format!(
                    "{name}已连续 {streak} 回合不高于 {:.0}：满 {} 回合项目被叫停",
                    hq.collapse_level, hq.collapse_turns
                ),
            ));
        }
    }
    lines.extend(covenant_block(&hq.covenant_zh, &hq.promises_zh));
    match last {
        Some(report) => lines.extend(year_news_block(report, style)),
        None => lines.extend(briefing_block(view)),
    }
    if let Some(crisis) = &hq.crisis {
        lines.extend(crisis_popup(crisis));
    } else if view.phase == GamePhase::Planning {
        lines.push(heading("发言框"));
        lines.extend(wrapped(
            " ",
            "   ",
            "t <发言>：定下本回合发布会的口径并结束本回合（t #n 用示例发言；只输入 t = 本回合不开发布会）",
        ));
    }
    lines
}

/// 回放用的右屏：某一年全部结算完的样子。
pub fn headquarters_of_year(report: &TurnReport, style: Style) -> Vec<String> {
    let mut lines = vec![heading(&format!(
        "右屏 · 地球指挥部 · 第 {} 回合结算后",
        report.turn
    ))];
    lines.extend(ledger_block(&report.earth, Some(report)));
    lines.extend(covenant_block(&report.covenant_zh, &report.promises_zh));
    lines.extend(year_news_block(report, style));
    lines
}

/// 这一年开头的地球账本：现金要把发射费加回去，情绪值按结算流水倒推。
fn year_start(report: &TurnReport) -> EarthSnapshot {
    let finance = &report.earth_outcome.finance;
    let settled = &report.earth_outcome.earth;
    let fees: f64 = report.launches.iter().map(|launch| launch.fee_musd).sum();
    EarthSnapshot {
        cash_musd: finance.cash_before_musd + fees,
        public_hype: settled.public_hype - finance.public_hype_delta,
        hype_expectation: settled.hype_expectation - finance.hype_expectation_delta,
        gov_trust: settled.gov_trust - finance.gov_trust_delta,
        vc_patience: settled.vc_patience - finance.vc_patience_delta,
        ..settled.clone()
    }
}

fn ledger_block(earth: &EarthSnapshot, last: Option<&TurnReport>) -> Vec<String> {
    let start = last.map(year_start);
    let change = |now: f64, pick: fn(&EarthSnapshot) -> f64| {
        start.as_ref().map_or_else(String::new, |start| {
            format!("（{}）", signed(now - pick(start), 0))
        })
    };
    let gauge = |name: &str, value: f64, pick: fn(&EarthSnapshot) -> f64| {
        pad_right(
            &format!(
                "{name} {value:>3.0} {}{}",
                bar(value, 100.0, 10),
                change(value, pick)
            ),
            36,
        )
    };
    vec![
        format!(
            " 现金 {:.0} M${} · 固定开销 {:.0} M$/回合",
            earth.cash_musd,
            change(earth.cash_musd, |earth| earth.cash_musd),
            earth.burn_rate_musd
        ),
        format!(
            " {}{}",
            gauge("公众热度", earth.public_hype, |earth| earth.public_hype),
            gauge("心理预期", earth.hype_expectation, |earth| earth
                .hype_expectation),
        )
        .trim_end()
        .to_owned(),
        format!(
            " {}{}",
            gauge("政府信任", earth.gov_trust, |earth| earth.gov_trust),
            gauge("VC 耐心 ", earth.vc_patience, |earth| earth.vc_patience),
        )
        .trim_end()
        .to_owned(),
    ]
}

fn covenant_block(covenant_zh: &str, promises_zh: &[String]) -> Vec<String> {
    if covenant_zh.is_empty() && promises_zh.is_empty() {
        return vec![" 对赌：没有 · 公开承诺：没有".to_owned()];
    }
    let mut lines = Vec::new();
    if covenant_zh.is_empty() {
        lines.push(" 对赌 没有".to_owned());
    } else {
        lines.extend(wrapped(" 对赌 ", "      ", covenant_zh));
    }
    if promises_zh.is_empty() {
        lines.push(" 承诺 没有".to_owned());
    }
    for promise in promises_zh {
        lines.extend(wrapped(" 承诺 ", "      ", promise));
    }
    lines
}

fn briefing_block(view: &GameView) -> Vec<String> {
    let hq = &view.headquarters;
    let mut lines = vec![heading("任务简报")];
    for text in [
        format!(
            "目标：{MVP_TOTAL_TURNS} 回合内把锈铁荒漠的宜居指数做到 {HABITABILITY_WIN_THRESHOLD:.0}。"
        ),
        format!(
            "败北：回合结算后现金小于 0；公众热度或政府信任连续 {} 回合不高于 {:.0}；星球冻成冰球且工程菌全灭。",
            hq.collapse_turns, hq.collapse_level
        ),
        "每回合：左屏组装、魔改、发射 → 右屏定下本回合发布会的口径 → 结算。口径是在本回合的数据出来之前定的。"
            .to_owned(),
    ] {
        lines.extend(wrapped(" ", " ", &text));
    }
    lines
}

/// 这一年右屏上发生的事：发布会、头条、邮件、大事、账目、质询记录。
fn year_news_block(report: &TurnReport, style: Style) -> Vec<String> {
    let outcome = &report.earth_outcome;
    let mut lines = vec![heading(&format!("第 {} 回合 · 新闻 / 邮件", report.turn))];
    if report.pr_statement_zh.is_empty() {
        lines.push(" 发布会 （本回合没开发布会）".to_owned());
    } else {
        lines.extend(wrapped(
            " 发布会 ",
            "        ",
            &format!("“{}”", report.pr_statement_zh),
        ));
    }
    for headline in &outcome.headlines_zh {
        lines.extend(wrapped(" ", "   ", headline));
    }
    if outcome.headlines_zh.is_empty() {
        // 地球一侧的 AI 这一年没有产出（调用失败后在模块内部降级）：账照常结，这里写明白，
        // 免得看起来像是漏画了。
        lines.extend(wrapped(
            " ",
            "   ",
            "（这一年的新闻没有写出来：地球一侧的 AI 没有产出，账目照常结算）",
        ));
    }
    if let Some(mail) = &outcome.scientist_feedback_zh {
        lines.extend(wrapped(" 邮件 ", "      ", mail));
    }
    if style.verbose {
        lines.extend(verdict_lines(report));
    }

    let mut first = true;
    for event in report.events.iter().filter(|event| {
        event.source_module == SourceModule::EarthAi && event.memory_weight >= HEADLINE_EVENT_WEIGHT
    }) {
        let lead = if first { " 大事 · " } else { "      · " };
        first = false;
        lines.extend(wrapped(lead, "        ", &event.display_zh));
        if style.verbose {
            lines.extend(wrapped("        EN ", "           ", &event.fact_en));
        }
    }

    lines.extend(wrapped(" 账目 ", "      ", &finance_zh(report)));
    lines.extend(hearing_block(report, style));
    if let Some(kept) = &report.memories_kept {
        lines.push(format!(
            " 记忆归档：这一轮留下 {} 条核心记忆（m 查看）",
            kept.len()
        ));
    }
    lines
}

/// 调试明细：Jev 的原始分。
fn verdict_lines(report: &TurnReport) -> Vec<String> {
    let Some(verdict) = &report.earth_outcome.verdict else {
        return vec![" Jev  本回合没有给出评估，只结算了固定收支".to_owned()];
    };
    wrapped(
        " Jev  ",
        "      ",
        &format!(
            "公众兴奋度 {}/10 · 画饼指数 {}/10 · 暴雷 {:.2} · VC 警报 {:.2} · 拨款获批 {:.2} · 舆论定调 {} · {} · 团队矛盾 {:.2}",
            verdict.public_excitement,
            verdict.hype_gap,
            verdict.media_scandal,
            verdict.vc_alarm,
            verdict.gov_grant_approved,
            labels::angle_zh(verdict.media_angle),
            verdict
                .reacting_scientist
                .map_or("没有科学家跳出来", labels::scientist_zh),
            verdict.team_conflict,
        ),
    )
}

/// 这一年的现金流水：年初 → 发射费 → 年终结算 → 质询。
fn finance_zh(report: &TurnReport) -> String {
    let finance = &report.earth_outcome.finance;
    let fees: f64 = report.launches.iter().map(|launch| launch.fee_musd).sum();
    let mut items = Vec::new();
    let mut add = |name: &str, amount: f64| {
        if amount.abs() > 1e-9 {
            items.push(format!("{name} {}", signed(amount, 0)));
        }
    };
    add("发射费", -fees);
    add("固定开销", -finance.burn_musd);
    add("发布会", -finance.pr_spend_musd);
    add("政府拨款", finance.gov_grant_musd);
    add("ApexVC 注资", finance.vc_funding_musd);
    add("众筹", finance.public_funding_musd);
    add("对赌违约扣款", -finance.covenant_penalty_musd);
    let settled = report
        .hearing
        .iter()
        .rev()
        .find(|exchange| exchange.result.next_round.is_none());
    if let Some(exchange) = settled {
        let (name, _) = labels::crisis_zh(exchange.kind);
        add(
            &format!("{name}结算"),
            exchange.result.earth.cash_musd - finance.cash_after_musd,
        );
    }
    let closing = settled.map_or(finance.cash_after_musd, |exchange| {
        exchange.result.earth.cash_musd
    });
    format!(
        "回合初 {:.0} M$ → {} → {:.0} M$",
        finance.cash_before_musd + fees,
        items.join("，"),
        closing
    )
}

fn hearing_block(report: &TurnReport, style: Style) -> Vec<String> {
    let mut lines = Vec::new();
    let mut previous_reply: Option<&str> = None;
    for exchange in &report.hearing {
        let (name, _) = labels::crisis_zh(exchange.kind);
        if exchange.round == 1 {
            lines.push(format!(
                " 质询记录 · {name}（筹码 {:.0} M$）",
                exchange.stake_musd
            ));
        }
        let answer = format!("你：“{}”", exchange.defense_zh);
        if previous_reply == Some(exchange.question_zh.as_str()) {
            // 追问就是上一轮的回复，不重抄一遍。
            lines.extend(wrapped(
                &format!(" 第 {} 轮 答 ", exchange.round),
                "          ",
                &answer,
            ));
        } else {
            lines.extend(wrapped(
                &format!(" 第 {} 轮 问 ", exchange.round),
                "          ",
                &exchange.question_zh,
            ));
            lines.extend(wrapped("        答 ", "          ", &answer));
        }
        previous_reply = Some(exchange.result.reply_zh.as_str());
        lines.extend(wrapped(
            "        回 ",
            "          ",
            &exchange.result.reply_zh,
        ));
        if style.verbose {
            let verdict = exchange.result.verdict.map_or_else(
                || "Jev 没有给出评估，这一轮不算数".to_owned(),
                |verdict| {
                    format!(
                        "说服力 {}/5 · 诚实度 {}/5",
                        verdict.persuasiveness, verdict.honesty
                    )
                },
            );
            lines.push(format!(
                "        Jev {verdict} → 系数 {:.1}",
                exchange.result.funding_multiplier
            ));
        }
    }
    lines
}

/// 危机弹窗：回合停在这里，等玩家的辩护。
pub fn crisis_popup(crisis: &CrisisContext) -> Vec<String> {
    let (name, stake_zh) = labels::crisis_zh(crisis.kind);
    let mut lines = wrapped(
        " ╔═ ",
        " ║  ",
        &format!(
            "危机中断 · {name} · 第 {} / {} 轮 · 筹码 {:.0} M$（{stake_zh}）",
            crisis.round, crisis.max_rounds, crisis.stake_musd
        ),
    );
    lines.extend(wrapped(" ║ ", " ║ ", &crisis.opening_zh));
    lines.extend(wrapped(
        " ╚═ ",
        "    ",
        "回合暂停：d <辩护> 作答（d #n 用示例辩护，i 看示例）",
    ));
    lines
}
