# ADR-0164：本局奖杯 = 赛季总奖杯的结算前后差值

> **决定**：另起一条独立的只读探针，每秒读一次
> `PlayerData → PlayerDataModel.autochessPerm → PlayerAutoChessPerm.seasons` 里各赛季的
> `SeasonInfo.trophyNum@0x38`；对局开始拍一张基线，结算后哪一项变了，差值就是本局获得的奖杯，
> 写进 `Records.trophy`，记录页头部显示「奖杯 +N」。
>
> **不用结算界面的 `AutoChessSettleGamePersonalViewModel`**（`curTimeGetTrophyNum@0x6C`）当主来源：
> 那个对象只在结算屏打开那十几秒存在，跳过 / 快速点掉 / HUD 重启就没了。
>
> **后续（2026-12-12）**：服务端写回奖杯比结算屏还晚十几秒，`state=7` 那一拍算差值的分支永远等不到
> （那十几秒里 `status` 早就没了）。差值改在奖杯探针值变化时算、并补写已落盘的 JSON，见 ADR-0173。

## 1. 数据链

```text
PlayerData
  +0x20  m_data → PlayerDataModel
          +0x140 autochessPerm → PlayerAutoChessPerm
                  +0x28 seasons → Dictionary<string, SeasonInfo>
                          SeasonInfo +0x10 versionId（赛季 id）
                          SeasonInfo +0x38 trophyNum（总奖杯）
```

- `Dictionary` 布局：`_entries@0x18`、`_count@0x20`，条目 `0x18` 一条
  （`hashCode@0` / `next@4` / `key@8` / `value@0x10`），数组数据 `+0x20`；
- 键是 il2cpp `String`（长度 `+0x10`、UTF-16 `+0x14`），值是 `SeasonInfo`；
- 不猜赛季：把**所有**赛季的 `trophyNum` 一起拍，结算后哪一项变了就是本局那个赛季。

## 2. 探针

- 独立线程，不依赖 `300` / 内存扫描 / 对局状态（主菜单也在读）；
- `PlayerData` 地址实机按类名扫一次要 **3~4 分钟**（`find_instances_by_class` 全堆），
  所以认到后写 `trophy.txt`（`pid addr`），HUD 重启先读缓存、用类名和
  `read_trophy_map` 双重校验；游戏换进程才重扫；
- 每秒读一次，值一变写一行 `[trophy] 赛季总奖杯 act3autochess=2607`。

## 3. 本局差值

- `poll` 第一次跑时把当前「赛季 → 总奖杯」存进 `RecBook.trophy_base`；
- `state=7/8/9` 时再拍一张，逐赛季相减；非 0 就写 `RecBook.trophy` 并写一行
  `[trophy] R14 本局 +N`；
- 服务端可能晚一两拍写回，结算屏持续十几秒，poll 每拍重试，读到一次就定住；
- 落盘 `Records.trophy`；显示格式见 ADR-0165（奖杯图标 + 数字，历史列表条目与详情头都带）；

## 4. 边界

- **HUD 必须在结算前启动**：基线是第一次 poll 拍的那张；HUD 在结算之后才启动就补不了；
- 如果对局期间赛季总奖杯被别的东西改动（赛季重置 / 活动补偿），差值会偏；正常一局内只有结算
  会写奖杯，这条概率很低；
- 服务端结算延迟超过结算屏持续时间时，这一局记不到（宁可没有，不拿估算值）；
- 结算界面那条 `curTimeGetTrophyNum` 只作交叉校验，不作为主来源。

## 5. 验收

`[trophy]` 日志：主菜单能读到 `act3autochess=2607`；对局结算出现 `本局 +N`；
`cargo test --lib`；`pnpm verify` 钉住 `trophy_snapshot` / `trophy_base` / `Records.trophy` /
`trophy.txt` 与记录页的「奖杯」。
