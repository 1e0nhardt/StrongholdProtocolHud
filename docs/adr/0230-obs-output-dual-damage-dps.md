# ADR-0230：OBS 输出卡并排显示总伤与 DPS

> **决定**：OBS 浏览器源的「输出」卡不再显示「总伤害 / DPS」切换按钮（`.st-seg` 只在桌面渲染）。
> 首领回合的数值改成同格并排 `xxw|xxw/s`：`compactStat(总伤)|compactStat(DPS)/s`；
> 「对领袖 · 榜单前三」逐行、「我方」逐行与「对领袖合计」汇总都写双值。
> 只作用 OBS 页（`IS_OBS`），桌面实况窗仍按 `liveMetric` 两档切换（ADR-0161 / 0179）。
> 普通回合的显示已由 ADR-0231 改为**整张输出卡不显示**（原「只写总伤」分支被取代）。

## 1. 为什么

- 2026-12-20 用户：「输出卡的总伤和dps同时显示出来，切换按钮不要了，格式：xxw|xxw/s。另外，普通回合只显示总伤即可。」
- OBS 页面是 `pointer-events: none` 的纯展示，切换按钮点不了；直播时同屏并列才看得到两个口径。
- 普通回合用户只需总伤，DPS 不上屏（随后 ADR-0231 改为普通回合整张卡不显示）。

## 2. 口径

- 作用域：`src/components/HudApp.vue` 的 `IS_OBS` 分支；桌面模板与 `liveMetric` 不变。
- 首领回合取实况投影的 `bossRound`（本回合有上行对领袖的击，ADR-0204）。OBS + `bossRound`：
  - 每个数值格 `.bd-dmg` 用 `obsOutputDual(damage, dps)`：
    `compactStat(damage) + "|" + (dps > 0 ? compactStat(dps) + "/s" : "—")`；
  - 榜单前三与「我方」两截的逐行都这样写；`dps = damage ÷ 本场游戏时钟`，用现成字段，不改算法（ADR-0163）；
  - 「我方 N 名 · 对领袖合计」后也写双值（`liveOutputTotal` / `liveOutputTotalDps`）。
  - 没有 `bossDmgRows` 的兜底卡头写 `R{round} · {双值}`；有榜单时卡头仍是 `R{round} · 领袖总生命 …`，不动。
- 普通回合（OBS 且 `!bossRound`）：**整张输出卡不显示**（ADR-0231 起；原先这一分支只写总伤）。
- 格式：`|` 两侧不留空格；数值沿用 `compactStat` 的万位缩写（`8478` 仍是 `8478`，没到一万不硬加 `w`）；
  没有时长（DPS = 0）那一份写 `—`，保留另一半。
- 窄宽兜底：`≤319px` 时输出行 gap 6 → 4、名次列 14 → 12px，收回 10px 给名字列；300 宽下双值也不省略名字。
- 百分比、悬停、口径不变。桌面 `.st-seg` 的「总伤害 / DPS」照旧可切。

## 3. 验证

- `pnpm type`、`pnpm verify`、`pnpm build`。
- 无头 Chrome 在 340px 宽渲染（mock 取最新一份 R15 的 `gameSecs=144.33`）：
  - 输出卡 `.st-seg` 数量 0；逐行值 `670w|4.64w/s` 等；合计行「我方 7 名 · 对领袖合计 885w|6.13w/s」；
    无横向溢出、无名字省略；
  - 普通回合的隐藏改为由 ADR-0231 的验证覆盖。
- 320 / 300 宽：输出双值不横向溢出；300 宽下 `贝洛内 P2`、`归溟幽灵鲨` 名字完整不省略。
- 桌面版仍走原 `liveMetric` 两档切换（ADR-0179 的断言仍通过）。
