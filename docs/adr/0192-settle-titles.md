# ADR-0192：结算称号 —— 结算名片读 `titleList`，历史详情输出区下方单独一段

> **决定**：结算落盘后起一条独立探针，读 `AutoChessSettleGameTeamViewModel.playerCardList`
> 里每张名片的 `titleList`（`comment_icon_*`），补写进对局记录的 `records.titles`；
> 「对局历史 → 详情」在**输出区下方**加一段「结算称号」，一人一行、称号 chip 按维度着色。
> 读不到就整段不画，**不拿本局统计反推称号**。

## 1. 为什么要它

结算时每位玩家的名片上会挂一串称号（`comment_1` … `comment_18`），但 HUD 之前只落了
`records.settle`（R14/R15 结果）和 `trophy`，历史里回看时看不到「这局谁拿了什么称号」。
用户 2026-12-12：「要做。放到历史记录输出区下方，单独一个区。」

## 2. 数据链

```text
AutoChessSettleGameViewModel.LoadData(prepare, settleInfo)
  └─ teamViewModel.LoadData(prepare, settleInfo, ActAutoChessData.playerTitleDataDict@0x88)
       └─ AutoChessSettleGameTeamViewModel.playerCardList@0x38   List<...PlayerCardViewModel>
            每张卡：uid@0x10（string）/ position@0x1c（int）/ titleList@0x48
              └─ List<...PlayerTitleViewModel>
                   每枚：picId@0x10（string，`comment_icon_1_0`）
```

- `ActAutoChessData.playerTitleDataDict` 的 18 条（6 维度 × 3 档）在
  `activity_table.json` → `activity.AUTOCHESS.act3autochess.V3_1.playerTitleDataDict`
  （`V3_1_1` 同）；前端把这张表落成 `src/titleCatalog.ts`。
- 第二条路（Lua 热修改写 / 名片还没建时）：`AutoChessSeasonSettleTeamInfo` 每人一条
  （`uid@0x10` / `uidIndex@0x18` / `card@0x28`），`card.titleList@0x10` 是 `List<string>`，
  直接给 `comment_*` id；这条不需要 UI 视图模型。
- 第三条路：`AutoChessSettleGameTeamView.m_playerCardList@0x118`（同盟页的 MonoBehaviour，
  名片可能已经渲染过；每张卡 `uid@0x10` / `position@0x1c` / `titleList@0x48`）。
- 第四条路：`AutoChessSettleGamePersonalViewModel.m_selfTeamInfo@0xD0`（`card.titleList@0x10`），
  只覆盖自己，但「同盟」页没打开时它通常还在。
- `point` = 0 特殊 / 1 普通；`rank` = 0 特殊 / 1 普通低档 / 2 普通高档。
- **客户端不存称号 id**：名片上只有 `picId`，所以 UI 那条路存 `pic`，`teamInfo` 那条路存
  `comment_*` id；前端 `titleByPic` / `titleById` 两种都能翻。
- 获得条件由服务端判定（官方只写到「一定比例 / 更多」），客户端表里没有数值阈值 —— 这一条
  只做「把发到每个人头上的称号记下来」，不重算条件。

## 3. 抓取：结算时先同步读一次，落盘后再补

`state=7` 只活 0.3 s（ADR-0174），而结算界面本身还挂十几秒；但玩家可能点得很快。
所以两条一起上：

1. `poll` 第一次进 `结算`、还没落盘时：**先等 400 ms，再同步读一次**（约 2~3 s），
   读到就随记录一起写进 JSON —— 这一条兜「玩家快速点掉结算屏」；
2. `save_match_json` 落盘后（`endReason = settle`）起一条线程 `spawn_settle_titles_probe(path)`：
   - 最多 8 次、每次间隔 500 ms；
   - 第一次失败时写一行现场（`类 N / 实例 N / 名片 N`），区分「对象没长出来」和「偏移变了」；
   - 读到就 `patch_saved_titles` 补进 JSON，写一行 `[titles]` 日志，线程退出。
3. 读不到就写一行日志，这一局不写 `titles` —— 历史里不出现这一段。

**类指针预热**：`class_from_name` 要扫整堆（2~3 s），放在结算那一刻做太慢。`memrounds::start`
（抓到 `300` 开扫时）起一条线程先把四条路用到的类指针都缓存（`TITLE_CLASSES`，按 pid：
team VM / teamInfo / team view / personal VM）；结算时只按类指针 `instances_of_class` 扫实例。

扫描口径（2026-12-12 实机，菜单态无结算对象）：`class_from_name + instances_of_class`
**2.4 s**；同一件事用 `find_instances_by_class`（堆里所有元数据区间槽先分组、再逐个解类名）
要 **29.6 s**，结算屏等不起，所以不走那条。

> 2026-12-12 20:18 那局第一次实机没读到：探针跑满 8 次，`records.titles` 为空。
> 结算屏可能被快速点掉；已加「同步读一次」和 `AutoChessSeasonSettleTeamInfo` 第二条路，
> 下一局按 `[titles]` 日志确认。

## 4. 落盘与补写

`Records` 多一格：

```json
"records": {
  "titles": [
    { "owner": 1, "uid": "36241935", "pic": "comment_icon_1_2" }
  ]
}
```

- 快照时 `titles` 恒为 `[]`（探针还没跑），`serde` 一定写出这一格；
- 探针补写只替换 `"titles": []` 的方括号内容，其余字节原样保留（与 ADR-0173 的
  `patch_saved_trophy` 同一套「先写临时文件再改名」）；
- 老存档没有 `titles` → 前端 `undefined`，整段不画。

## 5. 显示

历史详情里、`rec-boss`（输出区）之后，`rec-cards` 之前：

```text
结算称号
P1 牧夏   坚实盟约  可靠后盾  有备无患  …
P2 …      …
```

- 只列**能对上 `titleCatalog.ts` 的**称号；对不上（新赛季改名 / 表没带）就不画，不拿
  `comment_icon_*` 冒充中文名；
- 玩家优先按 `uid` 对回 `netScene.players[].index`，对不上才退回名片上的 `position`；
- chip 按维度在左边染一道细色（盟约 / 联防 / 装备 / 资金 / 精锐 / 领袖），
  高档描金边、特殊用虚线边；悬停写「维度 · 名称（特殊/高档/低档）」+「获得条件：…」；
- 获得条件写在 `titleCatalog.ts` 的 `cond`：特殊 6 个按官方明文，普通 12 个是官方/PRTS 的
  「一定比例 / 更多」口径，数值阈值官方没公开就照实写「阈值未公开」，不编数字；
- 一位玩家多个称号时按维度顺序排；没有任何可映射称号 → 整段不画。

## 6. 边界

- 结算界面被快速关掉 / 探针 10 s 内没等到名片 → 这一局没有 `titles`，历史里不显示，不猜；
- 只读：仍然只 `ReadProcessMemory`，不写游戏内存、不注入、不挂钩子；
- 称号条件不重算：`records.titles` 是**服务端发下来的结果**，不是 HUD 按统计推的。

## 7. 验收

- 日志：`[titles] 结算称号 N 条 / M 位玩家（已补写进 match-…json）`；
- 落盘：新一局 `records.titles` 非空；老存档没有这一格；
- 历史详情：输出区下方出现「结算称号」，一人一行；把 `titles` 删掉后整段不画；
- `pnpm type`；`pnpm verify`（钉住 18 项表、模板位置、探针 / 补写函数）；
- `cargo test --lib`：`Records.titles` 的 JSON 键名、补写只动 `titles` 数组；
- 实机：2026-12-12 22:35 那局第一次抓到 `records.titles`（P1 6 个称号），
  历史详情里显示正常；但只抓到 1 人 —— `read_settle_titles_from_team_info` 读到第一份
  teamInfo 就 `return`，已改成遍历全部并按 `(owner, uid)` 去重，实例上限提到 4096。
  结算界面仍开着时再读一次：**19 条 / 4 人**（P1 6 / P2 6 / P3 5 / P4 2），
  历史详情 4 行显示正常；该局 JSON 已按这次实读补齐。
