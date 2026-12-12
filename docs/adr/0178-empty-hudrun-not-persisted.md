# ADR-0178：两份窗口不许拿「空 HudRun」互相清场

> **决定**：`HudRun`（本局首领 / 禁约 / 战场 / 3 类）只有带**本局身份**的那一份才允许落盘。
> `liveRound` 跟随回合、`bountyStateOpen` 清悬赏档这两条路在「空本」时只改本地 `run`、不调 `persist()`；
> 真正清空只走显式的两条（`endedAt` / `endedSeq`）。

## 1. 现象

2026-12-12 01:32 那局：匹配到人之后，实况窗的本局首领 / 盟约一直是空的，直到进对局（抓到 `300`、
内存扫起来）才填上。用户以为是 802 出问题。

## 2. 排查

- **802 没晚**：`netsniff/300-1797010339.json` 是 802 写的，`src=match-802`，`mode_multi_abyss /
  act3autochess_m03 / boss_1 / 3 类 / 10 条禁约 / 4 人` 全在，时间 **01:32:19**；
- 实况窗 01:32:10–01:33:06 是**可见**的，不是被前台规则藏了；
- 加了 `[net]` / `[run]` 两行诊断后，日志里看到两个窗口在**互清**：

```text
[net] info scene net|boss_1|act3autochess_m03|bans=10   ← 前端确实拿到了 802 那份
[run] live 落盘(跟回合) boss=-|bans=0                    ← 空本落盘 → 广播
[run] live 落盘(识别/抓包) boss=boss_1|bans=10           ← 另一拍补回来
[run] info 落盘(跟回合) boss=-|bans=0                    ← 又被清 …
```

## 3. 根因

`HudRun` 是**跨窗口共享**的：前端 `persist()` → Rust 存 → `hud-run` 广播 → 两个窗口**整份替换**
（ADR-0099 的口径：不做增量合并）。

问题出在「跟随回合」和「悬赏档收尾」两条：它们把 `run.value` 原样加一格就落盘。而**刚换窗口 /
刚清场**那一刻 `run` 还是空本 —— 于是 `{...空本, round}` 被写进 Rust 并广播出去，把**另一个窗口**
刚填好的首领 / 禁约一起清掉；那个窗口下一拍从 `netScene` 补回来、又被清 —— 两个窗口互相清，
首领和盟约就一直是空的，直到内存数据（`live.scene`）也参与进来才稳定。

## 4. 修法

```text
runHasIdentity()：bossId / battlefieldNo / enemyTypes / bannedBonds 任一非空
  ├ liveRound 跟随回合：空本 → 只改本地 round，不 persist
  ├ bountyStateOpen 清悬赏档：空本 → 只改本地 bountyKeys，不 persist
  └ 显式清场（endedAt / endedSeq）：照旧 persist（那是真的清空）
```

- 「空本」不是错误状态：换窗口 / 刚清场 / 还没读到本局信息时它就该是空的 —— 只是**没有资格广播**；
- 空本期间 `round` 只跟本地（不进 config），等身份到了，下一拍 `dirty` 时连同 `round` 一起落盘；
- 诊断保留：`[net] <窗口> scene …`（抓包那份 `scene` 变化时一行）、`[run] <窗口> …`（首领 / 禁约 /
  战场变化时一行）、`[run] … 落盘(清场-…)`（只在清场时写）—— 下次再怀疑「802 没上来」，看这三行就知道
  断在哪一层。

## 5. 边界

- 不改成「按字段合并」：`hud-run` 的整份替换是 ADR-0099 定的，乱序时增量合并会拼错状态；
  这里只是**不给空本发言权**；
- 两个窗口仍然可能各有一份略旧的 `run`，但**旧不等于空**：带身份的那份落盘后，另一份收到广播就同步了；
- 真正的换局清空只认 `endedAt` / `endedSeq` 两个信号，与原来一致。

## 6. 验收

- 匹配到人后，日志出现一行 `[run] live boss=boss_1|bans=10|field=03` 之后**不再回退成 `-`**；
- 实况窗本局首领 / 盟约在匹配阶段（还没进对局）就显示，不等 `300`；
- `pnpm type`；`pnpm verify` 钉住 `runHasIdentity` 与两条「空本不落盘」的守卫。
