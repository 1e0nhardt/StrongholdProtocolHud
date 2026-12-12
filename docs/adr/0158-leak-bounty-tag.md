# ADR-0158：漏怪行把悬赏额外怪标成「悬赏」，不再标「召唤」

> **决定**：对局记录的漏怪行如果对得上 `Records.bounties`（同回合、同玩家、同敌人 id），
> 标签写 **「悬赏」**（暗红底），不再写「召唤」；悬停写「（悬赏额外）」。其它 `isToken`
> 条目仍写「召唤」。

## 1. 为什么

2026-12-10 R3 的「自制投石机」（`enemy_10162_mnctpt`）漏了一只，记录里带「召唤」——
那是服务端 `isToken=true` 的标记。但它其实是**悬赏额外加来的怪**（`records.bounties` 里
R3 P3 正是这只），不是召唤物。`isToken` 在游戏里的含义更接近「运行时生成、不是波次怪」，
悬赏额外怪也落在这一档；直接写「召唤」会让人误读。

用户 2026-12-10：「悬赏怪的行写『悬赏』。」

## 2. 口径

```text
bounty(row) = ∃ b ∈ records.bounties:
                b.round == row.round && b.owner == row.player && b.enemyId == row.enemy
```

- 对得上 → 标签「悬赏」（`rec-token rec-bounty`），悬停「（悬赏额外）」，**不再**写「召唤」；
- 对不上但 `isToken` → 仍写「召唤」；
- 数据不改：`isToken` 照旧读、照旧落盘；这只是显示层把两个来源叠起来看。

## 3. 边界

- 同一回合同一只怪既是波次怪、又是悬赏额外怪时，明细已按 `(回合, 敌人)` 合并成一行，
  无法再分——这一行标「悬赏」（因为确实有一只是悬赏加来的）。
- 老存档同样生效：`bounties` 一直在落盘（ADR-0047），不依赖 `inst`。

## 4. 验收

`pnpm verify` 钉住：`hudRecords.ts` 的 `bounty?: boolean` / `bountyKeys`、HUD 的
`rec-bounty">悬赏`，以及本篇存在。
