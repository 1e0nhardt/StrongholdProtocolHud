# ADR-0165：奖杯显示成图标 + 数字，历史条目也带奖杯

> **决定**：奖杯不再写「奖杯 +N」，改成**一枚奖杯图标 + 数字**（`TrophyBadge.vue`），
> 本局记录标题、历史条目的时间旁、历史详情头部都显示。详情头原来的结束方式标签
> （`结算` / `中途退出`）删掉，位置让给奖杯。

## 1. 为什么改

- `奖杯 +6` 读起来像「本局又加了 6」，而它其实是**本局获得数**；加号既占宽又容易被误解成增量符号。
- 历史列表一行只回答时间 / 策略 / 首领 / 特训，奖杯是每局最有价值的数字之一，但此前只在详情头露一次，翻列表时看不到。
- 详情头的「结算」来自 `endReason`：正常打完都是「结算」，中途退出才写「中途退出」。列表在 ADR-0111 里已经不画结果，详情头再重复一个「结算」没有信息量，位置让给奖杯。

## 2. 数据

历史列表只读 Rust 摘要，不读整份 JSON，所以摘要要带上奖杯：

```text
records.trophy（JSON）→ MatchSummary.trophy（history.rs）→ HistoryList 行
```

- `MatchSummary.trophy` 是 `Option<i32>`：老存档没有这一格 → `null`，列表不画；
- 详情头仍用 `histFile.records.trophy`，本局记录用 `Records.trophy`；
- 0 不画（没有读数 / 没有奖杯都不冒充一个「0」）。

## 3. 界面

- 图标不是手画线稿：从客户端 `autochess-ui/icon_trophy.png` 裁掉外框，把 50% 白掩码的 alpha
  归一到 255，再把主体 alpha 拉平（只留边缘过渡）——深色底上纯色 mask 不会像游戏材质那样给杯脚补光，
  不拉平下半截会发黑；成品 64×64 在 `src/assets/trophy.png`，用 CSS `mask` 染成方舟金；
- 组件：`TrophyBadge`，`count > 0` 才画；图标 `0.85em`，和数字差不多高（裁掉外框后不再放大）；
- 本局记录标题：`12px`；历史行时间旁：`14px`；历史详情头：`14px`（奖杯是要强调的数据，比正文大一档）；
- 只显示 `图标 + 数字`，不写「奖杯」、不加「+」；悬停写「本局奖杯 N」；
- 历史详情头的日期 / 结束时刻 / 时长不动，奖杯放在原结束方式标签的位置。

## 4. 结束方式标签

- 删掉 `rdh-res` 标签与 `histResult` 计算；
- `endReason` 仍保留在 JSON 和 `MatchSummary` 里（中途退出 / 解析失败等诊断还要用），只是不再占详情头一行。

## 5. 边界

- 老存档没有 `records.trophy` → 列表和详情都不画，不补 0；
- 历史摘要缓存按 mtime / size 失效，旧缓存没有 `trophy` 时重启 HUD 后重新解析即可；
- 奖杯为 0 的局不画（与 ADR-0164 的「没读到不估」一致）。

## 6. 验收

- `cargo test --lib`：摘要带 `records.trophy`（`Some(6)`），老存档为 `None`；
- `pnpm type`；
- `pnpm verify`：钉住 `TrophyBadge`、三处用法、`MatchSummary.trophy`、无 `rdh-res` / `histResult`。
