# ADR-0143：设置页第一组「实况窗卡片」—— 宽度、每张卡片的显示 / 默认折叠

> **决定**：设置浮窗里第一组是**实况窗卡片**：① 卡片宽度滑杆（260~480，缺省 320，落
> `config.liveWidth`）；② 七张卡片各一个「显示」开关（落 `config.liveCards[id].on`，至少留一张）；
> ③ 每张卡片一个「默认折叠」开关（落 `config.liveCards[id].folded`）。两份配置的写入口只有一个
> 补丁命令 `save_live_layout`（落盘 + 广播 `live-layout` + 按新宽度重摆实况窗）。

## 1. 「卡片宽度」就是**窗口宽度**

实况窗里的卡片一律铺满窗口（`.hud.live` 宽 100%，每块 `.st-block` 都是满宽），
所以「卡片宽度」没有第二条实现路径 —— 改的必然是 `hud` 这个窗口的宽度：

- 缺省 320（`hud::HUD_WIDTH`，ADR-0096 那一档）；
- 可调 260~480（`HUD_WIDTH_MIN` / `HUD_WIDTH_MAX`，Rust 与前端 `hudSections.ts` 同一组常量）；
- 宽度是**窗口尺寸**，不是 CSS：`plan_hud` 读 `config.liveWidth` 后 `set_size`，
  位置照旧夹进显示器（右缘加宽可能顶出屏幕，夹回来）；
- 改宽度不重算高度：用前端上一拍报的内容高度重摆一次，下一拍 `resize_hud` 再纠；
- 最小宽度取 260：再窄 R15「两张首领并排」时每张卡内宽只剩四十来像素，四维那两行会叠字
  （260 时内宽 46.5px，实测「生命 2.32w」不挤）；
- **最小高度同时从 220 收到 120**：卡片能逐张关掉，只留一张时内容本来就只有一百来像素，
  还按 220 撑高会在窗口底部留一块透明的死区（实况窗不穿透，那块会挡住游戏点击）。

## 2. 七张卡片

| id | 卡片 | 说明 |
|---|---|---|
| `boss` | 本局首领 | 首领 / 隐藏首领两张卡 |
| `bonds` | 盟约 | 本局可用盟约 |
| `rounds` | 出现回合 | 三类特训的「已记 / 应记」 |
| `mobs` | 本回合出怪 | 出怪卡与四维 |
| `bossdmg` | 对领袖输出 | 只在 R14 / R15 有数据时出现 |
| `output` | 输出 | 本回合我方干员总输出 |
| `bounty` | 悬赏 | 本回合额外怪 / 候选 / 已选 |

台账在 `src/hudSections.ts::LIVE_CARDS`（顺序 = 渲染顺序）。它和 `HUD_SECTIONS` **不合并**：
`status` 一个 section 里装着 `rounds` 与 `mobs` 两张卡，`bossdmg` 又没有自己的 section。

- **显示**：`liveCards[id].on === false` → 那一块整块不画（`showsHere(...) && liveCardOn(id)`）；
- **至少留一张**：最后一张开着的不许关（关掉实况窗会剩一块空底，挡住游戏画面上的点击）。
  开关本身置灰、悬停写「至少留一张卡片」；
- **默认折叠**：`folded === true` → 每次打开时这块是折着的。**本次运行里手动点过**的仍以手动为准
  （`liveShut` 有值就听它的，ADR-0097 那套不删）—— 设置改的是初值，不是当前状态。

## 3. 写入口与两份副本

```
设置浮窗（信息窗）
  └ patchLiveLayout({ width?, cards? })        ← 只改增量，另半份沿用现值
    └ invoke save_live_layout({ width, cards })
      ├ config.liveWidth / config.liveCards 落盘（save_config 的 keep 保住它们）
      ├ emit "live-layout"                  → 两个窗口各自的 config 副本跟上
      └ hud::apply_live_width()             → 按新宽度重摆实况窗
```

- **两个窗口都有配置副本**（ADR-0091 §6 的同一套），所以必须广播：实况窗要按新的显隐 / 折叠
  重画，信息窗自己那份也要和落盘一致；
- `save_config`（整份保存）把 `liveWidth` / `liveCards` 列进 **keep** —— 和 `hudPos` /
  `chessBonus` 一样，别让某个窗口的整份保存把另一个窗口刚改的值抹掉；
- 配置字段用 `serde_json::Value` 原样往返（`live_width` / `live_cards`），形状对不上也只丢这一个字段。

## 4. 验证

- Rust：`cargo check`；`config.rs` 两个 `Value` 字段 + `Default` 全 `Null`；`save_config` 的 keep
  元组含这两个；`save_live_layout` 注册进 `generate_handler` 并 `emit("live-layout")`；
  `hud.rs` 的 `live_width()` 夹在 `HUD_WIDTH_MIN..HUD_WIDTH_MAX`，`plan_hud` / `plan_info` 都用它；
- 前端：`LIVE_CARDS` 七个 id 顺序正确；每块 section 都有 `liveCardOn(...)` 门控；
  `shut()` 缺省取 `folded`、手动优先；设置组有宽度滑杆与七行「显示 / 默认折叠」；
  `live-layout` 监听把两份值写回 `config`；
- 实机：拖宽度滑杆 → 实况窗立刻变宽 / 变窄且不出屏；关掉一张卡 → 那块消失、其余上移；
  勾「默认折叠」→ 重开 HUD 后那块是折着的；手动展开过的块在本次运行里不再被设置带着折。

## 5. 不改什么

- 折叠按钮本身、块头即拖动柄（ADR-0097 / ADR-0098）不动；
- `HUD_SECTIONS`（块归哪个窗口）不动 —— 显隐是**卡片级**偏好，不改变「这块属于实况窗」；
- 信息窗的尺寸 / 位置（用户拖边框、`hudInfoSize`）与实况窗的位置（`hudPos`）读写路径不动。
