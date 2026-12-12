# ADR-0129：联防阶段不画输出卡；顺带把 `CharAdvancedStats` 弄全

> **决定**：`state == 5`（`AutoChessGameStateType.HELP_BATTLE`，即**联防阶段**）时，实况窗的
> 「输出」卡整块不画。理由不是数据不好看，而是这一段客户端报的行**既不是你的、也分不出是谁的**。
> 另外加一条取证探针 `[charadv]`，把 `CharAdvancedStats` 除总输出之外的字段摊开核实。

## 1. 为什么要藏

联防（有人漏怪、有人没漏时才出现，任何一回合都可能发生）这一段，队友的干员会整队站到你的场上。
客户端的 `charAdvancedStats` 是**按 charId 合并**的一张累加表，这一段往里写什么、写谁的，都没有
可靠依据区分 —— ADR-0128 的回合基线只能挡住「中途冒出来、又不在我板上」的行，挡不住
「本来就该在、但其实是队友」的那一批（它们从回合开始就在，落在基线里）。

与其给一个半真半假的榜，不如这一段空着。要看的数字，等这一段过去自然会回来（卡不冻结数据，
`char_output` 照常累加）。

- 判定用 `state`，不用「有没有联防行」：`5` 是游戏自己给 `HELP_BATTLE` 的定义，不做推断。
- 记录页不受影响：它只留 R14 / R15（首领回合），且那时按回合末的值落档。

## 2. `[charadv]` 探针

`CharAdvancedStats` 的结构来自 il2cpp dump（`TypeDefIndex 10181`）：

| 偏移 | 字段 | 用途 |
|---|---|---|
| `+0x10` | `Vector2 outputDamageRange` | 单次输出 min/max |
| `+0x18` | `Vector2 inputDamageRange` | 单次承受 min/max |
| `+0x20` | `float outputDamageTotal` | 总输出（已在用，负数） |
| `+0x28` | `List<float> outputElementDamageTotal` | 按元素分桶 |
| `+0x30` | `List<int> outputEpBreakCnt` | 元素破坏次数 |
| `+0x38` | `List<float> outputDamageByTypeTotal` | 按伤害类型分桶（物理 / 法术 / 真实） |
| `+0x40` | `List<CharacterSnapshot> snapshots` | 属性快照（反作弊，**无实例 id**） |

dump 是旧构建（ADR-0041），只有 `+0x20` 在活内存上证过。所以探针每回合挑**输出最高**的那条，写一行：

```
[charadv] R<n> char_xxx total=… out=[min,max] in=[min,max] elem=n:[…] ep=n:[…] type=n:[…] snaps=n words=[0x10=0x… 0x14=0x… …]
```

`words` 是 `0x10..0x48` 每个 4 字节的原始位型 —— 偏移若与这版客户端对不上，照着原始字一眼能看出来
（浮点该是有限值、指针该落在堆区）。核实以后如果 `outputDamageByTypeTotal` 真有内容，输出卡可以
加「物理 / 法术占比」那一列。

> 这三个 `List` 的实际读取方式在 [ADR-0135](./0135-charadv-inline-list-items.md) 修过一次：
> 之前少解了一次 `_items@0x10`，读的是 List 对象自己的尾巴，值当然每行都一样。
> 「有没有内容」这件事以修好之后的 `[charadv]` 为准。

## 3. 不做什么

- 不用 `snapshots` 去拆 `×N` 或认「这行是不是联防来的」：它只装属性与天赋/技能快照，**没有实例 id**。
- 不在联防阶段把卡「画成灰色 / 只留标题」：那仍然占着一块地方提示一个不可信的榜。
