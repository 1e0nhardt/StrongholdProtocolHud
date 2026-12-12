# ADR-0148：状态候选里「和链上阶段头对得上」的那批单独收、不设上限

> **决定**：`probes_in` 多收一列 `status_chain` —— 形状像状态对象**并且** `state` / `round` /
> `forceEndTs` 与链上阶段头对得上的那一批，**不设 20000/线程 的上限**；选型先取这一批
> （类名读不出也放过），选不到再退回按类名的全量候选。`[scan]` 多一列 `链=`。

## 1. 现象

2026-12-10 01:59 那局，记录页**盟约层数一个都没读出来**（`bondLayers` = 0，前两局分别是 392 / 309）。
整局日志都是这一行：

```text
[scan] 全量 段=2783 4199.6 MB 遍=1 命中=91875 状态=62003 状态名=0 状态选=- 锚=0x31811F4B0
```

`状态名=0` = 扫到的六万多个「形状像状态对象」的候选里，**没有一个类名对得上**
`AutoChessBattleSceneStatus`；于是 `status_addr=false` 整局，层数与权威出怪（`roundEnemies`）全空。
`find_status_only`（提示窗口那条捷径）也报 `提示窗口里没有状态对象`。

## 2. 对象其实在内存里

按类名直接找实例（`OpenProcess` + `ReadProcessMemory`，只读）能找到真正那一份：

```text
cls=0x3185800D0  uid=0  state=7  round=15  pad=0  ts=1796839324  l28=0x3C40C5600  l30=0x3C40C55A0
monitor=0
```

`monitor=0`、`state∈0..=110`、`round=15`（高 4 字节 padding 为 0）、两个 List 指针都像样 ——
`status_shape_at` + `status_lists_plausible` **全过**，类名也正是那个类。也就是说：
**不是「对象不在」，是它没进候选**。

## 3. 为什么没进候选

`probes_in` 里每条线程只收前 **20000** 个状态候选（`out.status.len() < 20_000`）：

```rust
if status_shape_at(&buf, p) && status_lists_plausible(&buf, p) {
    if v >= 0x1_0000 && … && out.status.len() < 20_000 { out.status.push((va, v)); }
}
```

那局候选 62003 个，四个线程里三个顶满 —— **顶满之后那段内存里的候选全被丢掉**，
而真正那份在 0x40033C2D0（4 GB 以上的私有堆区段，排在后面）。22:08 那局能选中，
纯粹是它当时排在两万条之内。

`find_status_only` 走的是「上一批对象待过的区段」，这次新地址不在里面，所以也没救回来。

## 4. 判据

链上阶段头（`state` / `round` / `forceEndTs`）本来就有：它对局根对象那条链（`read_chain_head`），
每拍都读。拿它在**缓冲区里**做一次比对，不额外读堆：

```rust
fn status_chain_match(buf, p, head) -> bool {
    round == head.round && state == head.state && (ts == 0 || (ts - head.force_end).abs() <= 2)
}
```

- 对得上的 → `status_chain`，**不设上限**（同一拍客户端就那么一两份，天然个位数）；
- 对不上的 → `status`，仍旧 20000/线程（那是老口径，只作兜底）。

## 5. 选型

先取 `status_chain`，用 `require_name = false`：

- 类名**读不出** → 放过（靠形状 + 链上阶段头 + 两个 List + 不是上一局这几道闸）；
- 类名读得出但**不是这个类** → 照旧跳过（那确实是别的对象）。

选不到再退回 `status` 那批（`require_name = true`），行为与以前一致。判重、排除上一局那份、
tie-break 用的 `status_bond_richness` 全不变。

## 6. 诊断

`[scan]` 行多一列 `链=`：

```text
[scan] 全量 段=… 命中=… 状态=62003 链=1 状态名=1 状态选=0x40033C2D0 锚=…
```

- `链=0` 且 `状态名=0`：链头也没对上 —— 该看 `read_chain_head` 那条链；
- `链=1` 但没选中：看后面那几道闸（过期 / 上一局 / 两个 List）。

## 7. 边界

- 链头取的是**上一拍**认到的对局根对象（这一拍的要等扫完才有）。根对象换过或读不出时
  传 `None`，退回老口径 —— 功能不变，只是少了这条捷径。
- 这一步只解决「候选被上限截掉」这一类。若真出现「对象不在堆里」或「形状判据对不上」，
  `链=` 会是 0，得另找原因。
