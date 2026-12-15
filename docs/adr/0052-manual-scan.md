# ADR-0052 内存扫描的生命周期：不跟着 HUD 自动开

> **决定**：扫描生命周期与 HUD 可见性彻底解耦 —— 打开 / 收起 HUD 都不碰扫描；开关由抓到新对局的 `300` 包自动开、对局结束自动关（ADR-0060）；结算并把对局记录落盘后自己收工，同时清空对局状态与记录板。

> **注（2026-12-15，ADR-0213）**：`AUTO_DONE` 布尔已删，worker 改为返回结束类型（`Settled` / `Abandoned` / `AlreadySaved` / `Stopped`），由线程外层统一发一次 `snapshot::finished`；`Poll::Done` / `DONE_SEED` / 结算只留 `session` 的口径不变，所有清场字段清单收进 `snapshot.rs`。

原定的「启动 / 扫描中」手动按钮已由 ADR-0060 取代：按钮与 `toggleLive` 删除，开关搬进 Rust 的 `netsniff::spawn_auto`。仍然有效：

- HUD 打开 / 收起都不碰扫描生命周期；
- 结算 + 记录落盘后**自己收工**（`AUTO_DONE` + `Poll::Done` + `DONE_SEED`，一局只收一次工）；
- 缓存快路（对象活着就点读、不重扫 5 GB）；
- epoch 计数而不是布尔；
- 退避与兜底重扫的梯度。

- 相关：ADR-0042（出怪识别） · ADR-0045（准备阶段的场景数据） · ADR-0050（结算落盘 JSON） · ADR-0051（浮窗「收起」） · ADR-0060（自动开关，取代手动按钮）

## 1. 背景

ADR-0042 起，扫描生命周期挂在 **HUD 可见性**上：`show_hud` → `memrounds::start()`，`hide_hud` → `stop()`。两个后果：

1. **打开 HUD 就先扫一遍游戏堆**（3~7 s / 几 GB），只想看一眼记录板也先吃一次扫堆；
2. 「一局」与「窗口可见」被绑死：随手 `Ctrl+Alt+H` 收起 HUD 记录就断，再打开只能从那一刻重新攒。

## 2. 扫描是独立的决定

一局 = 抓到新对局的 `300` 包开始、对局结束停止（ADR-0060）。窗口只是观众：打开、收起、再打开都不改变扫描在做什么，记录不会因收起 HUD 而断，也不会因打开 HUD 而白扫一遍游戏堆。

## 3. 开与关的两条语义

| 动作 | 语义 |
|---|---|
| 开（`rounds_start(force = false)`） | 走快路：上次扫到的对象还活着就直接点读，**不重扫 5 GB** |
| 关（`rounds_stop()`） | epoch +1，线程 100 ms 内发现自己过期就退出（不拖完一次 8 s 的扫堆），保留上一份排期 |

数字（读出几个回合、扫了多久）属「状态」，进悬停与日志。没提权 / 读不了 / 收工只换颜色（`warn` / `error` / `idle`）与悬停解释；没提权就开扫时 Rust 返回错误、`say()` 说出来。

## 4. 自动停：`Poll::Done`

判据不是「看到结算」，而是「**对局记录已经写成功**」，与 ADR-0050 的落盘同一条件：

```rust
if session.as_ref().map(|s| s.saved.is_some()).unwrap_or(false) {
    AUTO_DONE.store(true, Ordering::SeqCst);
    return Poll::Done;      // 线程自己收工，不需要谁来接管
}
```

写失败时 `saved` 还是 `None`，下一拍重试，**不会**因为「进过结算」就停掉把记录丢掉。线程退出后包装层把状态写成 `done` + 一句人话（带落盘路径）：

```
本局已结算：对局记录已保存（…\matches\match-….json），内存扫描自动停止。
```

前端听到 `phase === "done"` 冒一句提示（`say`），否则用户只会看到状态自己变了，像是出了 bug。

### 4.1 落盘的同时把对局状态清空

只把 `phase` 写成 `done` 的话，快照里 `rounds` / `status` / `scene` / `bounty` / `battlefield` 全留着；结算那一拍是**最后一拍**，之后再没有推送，HUD 会一直画打完的那一局（阶段卡在「结算」、15 回合排期与出怪卡片还在、首领 / 禁用盟约 / 悬赏现场都是上一局的）。

| 字段 | 处置 | 为什么 |
|---|---|---|
| `rounds` / `status` / `scene` / `bounty` / `battlefield` | 清空 | 全是这一局的运行时状态 |
| `records` | 清空 | 记录已写进 `matches/match-*.json`，屏上不必留（查看历史记录是后续功能） |
| `enemy_stats*`（debug 四维采样） | 清空 | 同上，且它带 `enemy_stats_round`，跨局不能留 |
| `session` | **保留** | note 要用它的落盘路径（唯一例外） |

`note` 同时写成「…内存扫描自动停止、**对局状态已清空**」。**前端那一半也要清**：`run.value = emptyHudRun()` + `persist()` 把**手动记录板**（`HudRun`：回合 / 首领 / 3 类 / 战场 / 悬赏候选 / 禁用盟约 / 排期指纹）归零，顺带清界面态（详情卡 / 展开的那一类 / 上一次识别结果 / 自动识别计数）。Rust 清**内存快照**、前端清**记录板**，缺一不可。

**信号用 `endedSeq` 而不是 `phase === "done"`**：`phase` 可能一直停在 `done`，这时再结束一局不产生变化、watch 不触发、记录板没清。`Snapshot.ended_seq` 只增不减（结算落盘 +1、「扫到已落盘的那一局」也 +1），前端每见 +1 清一次，幂等且不漏。

## 5. `show_hud` / `hide_hud` 不再管扫描

1. **`hide_hud` 不再 `stop()`**：收起 HUD 只是藏窗口，扫描继续；
2. **`show_hud` 不再 `start()`**：打开 HUD 不读游戏内存，`Ctrl+Alt+H` 不再先卡 3~7 s。

ADR-0042 那条「收起就停」不再是现行口径。新一局由 `300` 包触发 `start()`：清 `AUTO_DONE`、`phase` 从 `done` 走到 `scanning` / `live`，并 `force = true` 全扫（ADR-0060）。

## 6. 验证

- ``pnpm verify`**：`Poll::Done` / `AUTO_DONE` / 「`saved.is_some()` 才停」/ 包装层写 `done`、`hud.rs` 里**没有** `memrounds::start|stop` 调用、前端那句 `done` 提示；落盘后清空对局状态 + 记录板（`auto_done` 那一支必须清 `rounds` / `status` / `scene` / `bounty` / `battlefield` / `records` / `enemy_stats*`，**不许**清 `session`；前端必须 `run.value = emptyHudRun()` + `persist()`）。
- 预览：`?window=hud`（无演示数据）不画任何内存数据；`?window=hud-status` 这类有演示数据的页按「已开扫」处理。
- 实机：刚打开 HUD 时 `running=false` / `pid=null`；收起 HUD（`close_hud`）后 `running` 仍是 `true`，重新打开扫描仍在跑。
- 边界：落盘 JSON 出现的同时状态转 `done`、`note` 带那份路径，阶段 / 排期 / 出怪卡片 / 首领 / 悬赏 / 对局记录一起消失，记录板回到空态。
