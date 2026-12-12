# ADR-0135：`charAdvancedStats` 的三个 List 之前读错了 —— 少解一次 `_items` 指针

> **决定**：`[charadv]` 探针里读 `outputElementDamageTotal@0x28` / `outputEpBreakCnt@0x30` /
> `outputDamageByTypeTotal@0x38` 这三个 `List` 时，**先解 `_items@0x10` 拿到数组对象，再从
> `数组 + 0x20` 读元素**（与代码里其它 `List<T>` 的读法一致）。上一条「这三格是常量垃圾、
> 按元素 / 按伤害类型分桶这条路走不通」的结论作废，改由下一局实机数据判定。

## 1. 症状

2026-12-08 那批 `[charadv]` 每行都长这样（不同角色、不同回合，值几乎一样）：

```
[charadv] R13 char_143_ghost total=1135 out=[-1135,0] in=[0,0]
    elem=5:[0,0,0,0,1.7294336e-25] ep=5:[0,0,0,0,1822820400] type=6:[0,0,0,0,1.5982424e27,0]
```

`1.5982424e27` / `1822820400` / `1.7294336e-25` 在不同干员身上反复出现 —— 数据如果真是「本回合
各元素打了多少」，不可能每行一模一样。当时把它判成「这版客户端不填这份数据」，并放弃了
物理 / 法术占比。

## 2. 根因：读了 List 对象自己的内存

同一行的 `words=` 已经把 List 对象的指针打出来了：

```
0x28=0x9c8cfcc0 0x2c=0x3   → List<float> 对象 @ 0x39C8CFCC0
0x38=0x9c8cfc30 0x3c=0x3   → List<float> 对象 @ 0x39C8CFC30
```

而旧代码是：

```rust
let p = rd_u64(h, val + o);            // ← List 对象
(0..n).map(|i| rd_f32(h, p + 0x20 + i * 4))   // ← 直接在 List 对象 + 0x20 上读元素
```

`List<T>` 自己只有 `_items@0x10` / `_size@0x18` / `_version@0x1C` / `_syncRoot@0x20` 这几格，
**元素在 `_items` 指向的那个数组对象里**（数组对象 `+0x20` 起）。所以旧读法读到的是
「List 对象后面那几格 / 相邻对象的头」，跨角色重复出现同一批常量就不奇怪了。

代码里其它地方（`status.roundEnemies`、`RoundEnemy` 组、快照数组）都是先解 `_items` 再
`arr + 0x20 + i * stride` —— 只有这一处漏了这一步。

## 3. 处置

```rust
let list_data = |o: usize| -> usize {           // List 对象 → _items（数组对象）
    let lp = rd_u64(h, val + o) as usize;
    if lp == 0 { 0 } else { rd_u64(h, lp + 0x10) as usize }
};
let list_f32 = |o, n| { let arr = list_data(o); /* 读 arr + 0x20 + i*4 */ };
```

`_size` 仍从 `List + 0x18` 读（长度本身是对的：5 / 5 / 6，与 dump 里那三格一致）。

## 4. 实机验证（2026-12-08 23:32 那局）

修好之后 13 条 `[charadv]` 全部是有限真值，非 0 只落在 index 1 / 2：

```
[charadv] R2 char_127_estell … type=6:[0, 1271.2, 0, 0, 0, 0]     ← 物理
[charadv] R3 char_492_quercu … type=6:[0, 0, 120.9, 0, 0, 0]      ← 法术
```

桶名按 dump 里 `Torappu.Battle.DamageType` 的声明顺序（6 个值恰好对上 List 的 6 格）：
**`NONE / PHYSICAL / MAGICAL / PURE / HEAL / ELEMENT`** —— 也就是 index 1 物理、2 法术、3 真实、
4 治疗、5 元素。本局 13 条里 8 条走 index 1、5 条走 index 2，与「近战打物理、术师打法术」对得上。

顺带两条：

- `elem`（`outputElementDamageTotal`）5 格仍全 0：本局没有元素伤害，或者这版不填 —— 这条**没有**
  被本次修复证明，别再拿它当结论；
- `in=[min,max]` 现在会出非 0（如 `[-70,320]`）：承受伤害的 min/max 是填的，之前一直读 0 是因为
  挑中的那条恰好没承受伤害（`+0x18/+0x1C` 的读法没问题）。

## 5. 待验

下一局 R2 之后看 `[charadv]` 的 `elem` / `type`：

- 出现有限、非全 0、且随回合增长的值 → 按元素 / 按类型分桶是真数据，输出卡可以加「物理 / 法术 / …」拆分；
- 仍然全 0 → 那才是「这版客户端不填这份数据」，这条路再关，并且这次是有据可查的关。

后续：`type` 那一路已经按非零真值收口，拆分只进悬停、同时落进对局记录（ADR-0136）。
`elem` 仍是全 0，按本节的第二条继续挂着。

顺带一条：`outputDamageRange@0x10` 的 `Vector2(min,max)` 旧读法是对的（`out=[-1135,0]` 的
`-1135` 就是单次最高伤害），本 ADR 不动它。
