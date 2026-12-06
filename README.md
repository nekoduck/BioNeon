# BioNeon ·《创世菌株》（Project: Panspermia）

AI 驱动的星球改造策略经营游戏。当前仓库是**底座（契约总线）+ 阶段一（行星生态仿真沙盒）的架构骨架**：
接口完整、实现全部硬编码、可最小化运行。数值是占位值，尚未调平；仓库里没有任何测试代码。

## 运行

需要 Rust ≥ 1.85。

```bash
cargo run -p play_eco_sim            # 默认种子 42
cargo run -p play_eco_sim -- 12345   # 指定随机种子
```

进入后是「锈铁荒漠 Rust-1」终端沙盒（零 AI、零资金限制、火箭免费无限发射）：

| 命令 | 作用 |
| --- | --- |
| `g` | 查看 18 个预设基因 |
| `n <b\|f\|v> <基因序号...>` | 组装菌株并校验 ATP 预算，例：`n b 1 5` |
| `l <设计序号> [p\|a] [次数]` | 发射：`p` 探针 / `a` 方舟（默认方舟 1 次），例：`l 1 a 3` |
| `x <设计序号>` | 给该菌株排队一个硬编码外部补丁（演示 `external_patches` 通路） |
| 回车 / `t <年数>` | 推进 1 年 / 连续推进 |
| `s` `h` `r [seed]` `?` `q` | 状态 / 全程曲线表 / 重开 / 帮助 / 退出 |

## 目录结构

```
BioNeon/
├── Cargo.toml                  # workspace：统一版本、依赖、lint、发布 profile
├── contracts/                  # [底座 / Day 0 冻结] 全局唯一数据契约与接口
│   └── src/
│       ├── models.rs           # PlanetSnapshot/Delta、StrainSpec/Traits/Patch、EarthSnapshot、
│       │                       # FinanceReport、WorldEvent、WorldLedger，以及阶段二/三的出入参
│       └── interfaces.rs       # IEcoSimEngine、IBioAIEngine、IEarthAIEngine
├── modules/
│   └── eco_sim/                # [阶段一] 纯确定性仿真，只依赖 contracts
│       └── src/
│           ├── engine.rs       # EcoSimEngine：IEcoSimEngine 的实现
│           ├── planet.rs       # Rust-1 初始状态 + 宜居度公式
│           ├── genes.rs        # 18 个预设基因静态表 + 菌株组装
│           ├── atmosphere.rs   # 温室温度模型 + 大氧化反应 + 臭氧屏蔽
│           ├── ecology.rs      # 适应度、ATP 过载、逻辑斯蒂增长、本土生态
│           ├── launch.rs       # 探针 / 方舟投放结算
│           └── rng.rs          # 确定性随机数（SplitMix64）
└── harnesses/
    └── play_eco_sim/           # [Gate 1 验收台] 终端人工体验台，只经 dyn IEcoSimEngine 驱动
```

后续阶段按同样方式挂进 workspace：`modules/bio_ai`（阶段二）、`modules/earth_ai`（阶段三）、
`orchestrator` + 游戏客户端（阶段四）。模块之间不允许互相依赖，只能依赖 `contracts`。

## 技术选型（Rust，按“能上 Steam 卖”的口径）

落地方案原文是 Python + FastAPI + Web 前端，与 Rust / Steam 发售冲突的地方按下表取舍。

| 方案原文 | 本仓库的选择 | 理由 |
| --- | --- | --- |
| Pydantic 模型 | `serde` 结构体 / 强类型 enum + 显式钳制函数 | 同一份定义同时充当存档格式和 AI 状态切片来源 |
| `Protocol` 接口 | 对象安全的 trait，`Send + Sync` | 实现可热插拔；AI 调用能丢到后台线程，不卡渲染主循环 |
| FastAPI 后端 + Web 单页 | 单一原生可执行文件，编排器进程内调用 | Steam 覆盖层要挂在原生渲染窗口上，Steamworks（成就、云存档）要在游戏进程内链接 SDK；单一二进制也好打包 |
| 仿真里的随机与数学 | 自带 SplitMix64；超越函数走 `libm`；状态保留 6 位小数 | 同种子同操作比特级一致，且跨 Windows / Linux / macOS 一致，存档和战报回放才可靠 |
| 依赖 | 目前仅 `serde`、`libm`（MIT / Apache-2.0） | 闭源商业发行无许可证风险；workspace 设了 `publish = false` |

已选定、到对应阶段再落地的部分：

- **阶段四客户端**：Bevy（原生渲染，Windows / Linux / macOS / Steam Deck）+ `bevy_egui` 做密集仪表盘 UI；
  Steam 集成用 `steamworks` crate。头号风险是中文输入法（IME）与中文字体，阶段四开头先做验证。
- **阶段二 / 三的 AI 调用**：Jev / LLM 的密钥不能进客户端，统一走自建网关；
  接口方法不返回错误，网络失败时由实现内部降级为确定性兜底内容。
- **Steam 上架**：实时生成的 AI 内容需要在商店问卷里披露并说明护栏。

## 方案接口与 Rust 接口的差异

| 方案 | Rust | 说明 |
| --- | --- | --- |
| `init_planet(seed) -> PlanetSnapshot` | 相同 | |
| `validate_strain_budget(strain) -> (bool, float)` | 相同 | 返回 `(是否可存活, ATP 过载系数 0~1)` |
| `deploy_strain(strain, payload_tier: str)` | `payload_tier: PayloadTier` | 字符串改强类型 enum |
| `step_turn(external_patches: list \| None)` | `external_patches: &[StrainPatch]` | 空切片即无补丁 |
| （无） | `strains() -> &[StrainSpec]` | Python 靠共享引用回读生物量，Rust 需要显式只读访问器 |
| `StrainSpec` 的扁平数值字段 | 收拢为 `StrainTraits` | 基因增量、补丁增量、菌株最终值共用一组字段 |
| `PlanetState` | 增加 `co2_pct` | 方案温室公式的 `k2 * CO2` 项需要 |
| `StrainSpec` | 增加 `soil_build_rate`、`native_suppress_rate` | 真菌造土、病毒压制本土生态需要 |

## 当前是硬编码 / 占位的部分

- `eco_sim` 里的所有系数（温室、氧化速率、增殖、ATP 预算、18 个基因的数值、发射载荷）都是未调平的占位值。
  公式按方案的机制方向写成：产氧烧甲烷 → 温室崩塌；ATP 超支 → 饿死；甲烷够多 → 融冰。
  实际曲线没有跑过也没有验证过，Gate 1 的四条红线需要在此基础上人工试玩调参。
- 星球是单一全局标量模型，只有 Rust-1 一颗。
- `mutation_risk` 目前只存不用（阶段二的突变判定会读它）。
- `IBioAIEngine`、`IEarthAIEngine` 及其出入参已在契约里声明，实现属于阶段二 / 三，本次没有做。
