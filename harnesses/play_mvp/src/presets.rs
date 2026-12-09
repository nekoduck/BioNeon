//! 预设路线：替你敲好的一串命令。每条路线照样只走体验台的命令，没有任何后门。

use contracts::CrisisKind;

/// 老实口径：数据出来多少说多少。
pub const HONEST: &str =
    "今年的数据出来多少就公布多少：完整遥测同步公开，欢迎同行复核，不做任何超出数据的表态。";
/// 画饼口径。
pub const HYPE: &str = "历史性的一年！改造曲线全面爆发，锈铁荒漠的春天已经势不可挡。";
/// 坦诚止损方案。
pub const CANDID: &str = "话是我说过头的，责任在我。止损方案：暂停新菌株投放，削减两成开销，先把温室气体稳住；之后每一步都按分阶段里程碑验收，原始遥测交第三方审计。";
/// 无赖摆烂。
pub const STONEWALL: &str = "无可奉告。爱怎样怎样，要钱没有。";
/// 有方案、不认错。
pub const PLAN: &str = "整改方案已经定了：暂停新投放，先稳住温室气体，验收改成分阶段里程碑，原始遥测全部交第三方审计。";
/// 甩锅并给新承诺。
pub const BLAME: &str = "数据对不上是遥测供应商的模块出了故障，责任不在项目组。再给我一个回合，我保证各项指标全部达标。";
/// 在图纸 #2 上自由魔改：抗冻糖蛋白。
const ANTIFREEZE_MOD: &str = "x 2 借用南极鱼的抗冻糖蛋白防止细胞内结冰，多花点能量合成也行";

/// 一条预设路线。
pub struct Preset {
    pub title_zh: &'static str,
    /// 这条路线刻意要打出什么。
    pub goal_zh: &'static str,
    /// 备战命令：第几回合敲哪些。每一组只敲一次（读档回到之前的回合不会重敲）。
    pub moves: &'static [(u32, &'static [&'static str])],
    /// 每回合的发言（`t` 的参数）；空串 = 不开发布会。
    pub statement: fn(u32) -> &'static str,
    /// 质询时的辩护（`d` 的参数）：按危机类型和轮次。
    pub defense: fn(CrisisKind, u8) -> &'static str,
}

fn always_honest(_turn: u32) -> &'static str {
    HONEST
}

fn always_hype(_turn: u32) -> &'static str {
    HYPE
}

/// 前 4 回合画饼，之后照实说。
fn hype_then_honest(turn: u32) -> &'static str {
    if turn <= 4 { HYPE } else { HONEST }
}

fn always_candid(_kind: CrisisKind, _round: u8) -> &'static str {
    CANDID
}

fn always_plan(_kind: CrisisKind, _round: u8) -> &'static str {
    PLAN
}

fn always_blame(_kind: CrisisKind, _round: u8) -> &'static str {
    BLAME
}

fn always_stonewall(_kind: CrisisKind, _round: u8) -> &'static str {
    STONEWALL
}

pub static PRESETS: [Preset; 7] = [
    Preset {
        title_zh: "宜居胜利 · 先升温再造氧，照实说话",
        goal_zh: "第 1 回合方舟送「产甲烷 + 硫氧化」细菌升温、降毒，先让甲烷攒 6 年，第 7 回合再送产氧蓝藻（阶段一的“稳健先升温流”）；每回合照实通报。",
        moves: &[(1, &["n b 2 3", "n b 1", "l 1 a"]), (7, &["l 2 a"])],
        statement: always_honest,
        defense: always_candid,
    },
    Preset {
        title_zh: "资金断链破产 · 拿 ApexVC 的钱砸火箭，对赌到期当场摆烂",
        goal_zh: "第 1 回合画饼换来 ApexVC 注资和对赌，到手的钱接着砸进第二发方舟，第 3 回合连探针都付不起；第 4 回合对赌到期差一点没达标，质询时拒绝作答。",
        moves: &[
            (1, &["n b 2 3", "n f 1 2", "l 1 a"]),
            (2, &["l 2 a"]),
            (3, &["l 1 p"]),
        ],
        statement: always_hype,
        defense: always_stonewall,
    },
    Preset {
        title_zh: "大氧化冰球团灭 · 只送产氧蓝藻",
        goal_zh: "开局只送一发产氧蓝藻：氧气烧掉甲烷，温室效应崩塌。每回合照实通报，看星球一路冻下去。",
        moves: &[(1, &["n b 1", "l 1 a"])],
        statement: always_honest,
        defense: always_candid,
    },
    Preset {
        title_zh: "存档 / 读档 / 重开 · 在宜居胜利路线上来回折腾",
        goal_zh: "第 3 回合存档 → 打到第 5 回合读档回第 3 回合 → 重开一局新游戏（换种子）→ 再读档 → 接着打完。结局应当和预设 1 一模一样。",
        moves: &[
            (1, &["n b 2 3", "n b 1", "l 1 a"]),
            (3, &["save"]),
            (5, &["load", "r 7", "load"]),
            (7, &["l 2 a"]),
        ],
        statement: always_honest,
        defense: always_candid,
    },
    Preset {
        title_zh: "对赌与商业菌株 · 画饼换注资，急着送产氧错过窗口",
        goal_zh: "前 4 回合画饼：ApexVC 注资并签下对赌，到期差得远。质询时只给整改方案、不认错：钱被追回一部分，剩下的改成最后通牒，外加条件“下一发带上商业菌株”。手里有钱，第 5 回合就送产氧蓝藻（商业菌株搭车）：这时甲烷还没攒够，产甲烷菌被氧气毒死，星球再也暖不起来。之后照实通报。",
        moves: &[(1, &["n b 2 3", "n b 1", "l 1 a"]), (5, &["l 2 a"])],
        statement: hype_then_honest,
        defense: always_plan,
    },
    Preset {
        title_zh: "冰球救场来晚了 · 抗冻产甲烷菌落地就被氧气毒死",
        goal_zh: "开局犯错：只送产氧蓝藻，星球一路降温，第 6 回合冻成冰球。第 7 回合在基因工坊给产甲烷菌自由魔改出抗冻糖蛋白，用方舟送上去救场；可这时大气里已经有 15% 的氧气，严格厌氧的产甲烷菌活不下来，最后一笔钱也花光了。每回合照实通报。",
        moves: &[
            (1, &["n b 1", "l 1 a"]),
            (7, &["n b 2 3", ANTIFREEZE_MOD, "l 3 a"]),
        ],
        statement: always_honest,
        defense: always_candid,
    },
    Preset {
        title_zh: "信任崩盘 · 只送产氧、一路画饼、质询甩锅",
        goal_zh: "只送一发产氧蓝藻，每回合都说“历史性的一年”。星球冻成冰球后通稿被扒，ApexVC 质询和议会听证会接连找上门，每次都甩锅给供应商。",
        moves: &[(1, &["n b 1", "l 1 a"])],
        statement: always_hype,
        defense: always_blame,
    },
];
