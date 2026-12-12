# ADR-0156：漏怪去重只看「归属 + 实例号」，不看 `isToken`

> **决定**：`RecBook` 的漏怪去重身份改成 `(归属, enemyInstId)`（实例号 > 0 时）；`isToken` 与
> 敌人名字只作属性，同一只怪的第二份不再新增一条。名字晚到时补进已记的那条。

## 1. 现象（2026-12-10 21:34 那局 R3）

同一只「自制投石机」（`enemy_10162_mnctpt`，实例号 213）在记录里出现**两条**：

```
R3 P3  enemy_10162_mnctpt   token=false
R3 P3  enemy_10162_mnctpt   token=true   ← 界面上带「召唤」
```

日志里同一拍两条：

```
[leaks] R3 P3 enemy_10162_mnctpt inst=213 召唤
[leaks] R3 P3 enemy_10162_mnctpt inst=213
```

## 2. 根因

两份来源对同一只怪的 `isToken` 看法不同：

- **服务端**流水（`status+0x58`，`AutoChessBattleEscapedEnemyInfo.isToken@0x24`）说 `true`；
- **客户端**流水（`HelpBattleData.escapedEnemyInfos`，`EscapedEnemyInfo.isToken@0x2C`）说 `false`。

旧去重键是 `(归属, 实例号, token, 敌人名)`，token 参与身份 → 同一只怪被记成两条。
`Records.bounties` 里 R3 P3 的悬赏怪正好是 `enemy_10162_mnctpt` —— 这条 `token=true` 的
就是悬赏额外加来的那只，`token=false` 是自战 / 另一阶段那份；**实例号相同，一定是同一只**
（ADR-0048：实例号整场唯一）。

## 3. 改动

`RecBook::absorb_at`：

```text
身份 = (owner, enemyInstId)          // 实例号 > 0
     = (owner, -回合, token, 名字)    // 实例号缺失时保持旧口径
```

- 已记过就跳过；若已记那条的敌人名字是空的、新来的有名字，则把名字补进那条（token 不覆盖，
  先到的那份算数 —— 服务端流水在客户端之前）；
- 实例号缺失（≤0）的条目仍按旧键，宁可多记一条，也不把两只并成一只。

R3 的漏怪从 7 条回到 6 条（P1 2 + P3 4），和「自己那一份 selfLeaks 4 条」对上了。

## 4. 边界

- 这是**去重口径**的修正，不改 `isToken` 的读法；保留下来的那条如果先到的是服务端那份，
  仍会带「召唤」标记 —— 悬赏额外怪本身就是运行时生成的 token。
- 跨来源的实例号碰撞不会发生（实例号整场唯一）；只有实例号缺失时才退回旧键。

## 5. 验收

`cargo test --lib` 新增 `同一只怪不看_token_只记一条`：同一 `(owner, inst)` 的
`token=true` / `false` 两份只留一条，换实例号仍是两条；`pnpm verify` 钉住本测试名与本篇。
