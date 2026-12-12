# ADR-0118：服务端状态对象缺失时按心跳重扫，poll 有心跳与 panic 兜底

> **决定**：只要服务端状态对象（`AutoChessBattleSceneStatus`）没扫到、而游戏心跳还在，就**周期性重扫**
> （4 拍 ≈ 2 s 起判，20 s 节流），不再要求「链上状态也在」；poll 每 10 s 往 `app.log` 写一行
> `[poll]` 心跳（阶段 / 回合 / 是否拿到状态地址 / 链 / 行数 / 场景 / 最近一次重扫原因）；
> 整个 `poll` 包一层 `catch_unwind`，panic 写一行 `[poll] panic：…` 后按重扫继续，不再静默死线程。

## 1. 现象

2026-12-06 23:41 那局（`act3autochess_m04`、`seed=114139074`）：`300` 到达后 12 s 扫堆，结果是

```
扫描：rows=0 @— scene=true status=false root=true center=true self=false static=4
```

之后整整 48 分钟没有一行 `读数`、没有一行 `重扫`，看板停在「扫描中」，回合计数 / 出怪 / 悬赏全部没有数据；
用户侧看到的就是「回合出怪、回合计数后续都没读到数据了」，自己选的那张悬赏卡也提前没了。

两个盲区叠在一起：

1. `读数` 只在快照**变化**时写。poll 卡在「有根对象、没有状态」这一态时，值一直不变 → 日志完全沉默，
   分不清「没变化」和「线程死了 / 卡住了」。
2. 重扫条件 ①-1b 要求 `status.is_some()`（链上状态先读出来）。这局连链上状态也没读到，
   于是永远不满足重扫条件 —— 而且重扫本身只在 `Poll::Rescan` 时写一行，静默重扫同样看不见。

## 2. 口径

| 情形 | 动作 |
|---|---|
| `c.status_addr` 缺 + 外核心跳在（30 s 内有 6101 包） | 4 拍（约 2 s）后重扫，**20 s 节流** |
| 重扫 | 仍走原来的「先按区段提示、再全量」两步；`why` 记最近一次原因 |
| poll 每 10 s | 写一行 `[poll] …`（无论值是否变化） |
| poll panic | 写 `[poll] panic：…`，按 `Poll::Rescan` 继续 |

状态地址在、只是链上状态缺的情形也照旧按 ①-1 重扫；两条判据互不替代。

## 3. 边界

- 心跳只写日志，不上界面、不参与任何门控。
- 组节流沿用现有常量（`NO_SERVER_STATUS_TICKS = 4`、`NO_SERVER_STATUS_GAP_SECS = 20`），
  不会把 48 分钟变成高频全量扫描。
- `catch_unwind` 只包 poll 这一拍；panic 后状态锁若是 poison，`with_state` / 读取侧已有
  `unwrap_or_else(|e| e.into_inner())` 兜底。

## 4. 改到的文件

- `src-tauri/src/memrounds.rs`：①-1b 条件放宽（`c.status_addr.is_none()`）、`[poll]` 心跳、
  `catch_unwind` + `[poll] panic` 日志
- `src/components/HudApp.vue`：自己选的那张悬赏卡在「读不到当前回合」时不再按选择屏时限提前收
  （只要还在这一局里就继续挂到出怪回合结束）
- `docs/adr/0087-bounty-offer-collapse-on-prep.md`：补「读不到回合时自己那张不提前收」
