# ADR-0172：棋子默认档位按玩家 box 初始化（设置页按钮）

> **决定**：设置浮窗新增一组「棋子默认档位」，按钮「初始化」调用新命令 `player_chess_tiers`，只读 `PlayerData.m_charIdInstMap@0x30`，按 `evolvePhase*1000 + level` 落到四行表的 0..3 档；前端用这份结果写满 `config.chessBonus`（未持有 = 0），再走 `save_chess_bonus` 落盘 + 广播。不新增 Tab / 窗口，不改手动逐人选择。

## 1. 背景

棋子图鉴（ADR-0089）的额外加成档位是**每名干员独立**存在 `config.chessBonus[charId]`；没有记录过的干员缺省 3（精二60级）。这个缺省是占位值：真实 box 里大量干员不是精二60，未持有的更应该是 0（无加成）。用户 2026-12-11：

> 「我不是要这张表，是要计算的结果，用于设置 hud 中棋子的默认练度。」

四行表的机制已在 `docs/research/卫戍协议_干员养成加成表.md` 定案：表本身是本地 gamedata，真正要的是**玩家 box 里每名干员的档位**。逐人点 144 次不现实，所以在设置里放一个显式初始化按钮。

## 2. 数据链

```text
PlayerData.m_charIdInstMap@0x30   (Dictionary<string, PlayerCharacter>)
  → PlayerCharacter.charId@0x18
  → level@0x20
  → evolvePhase@0x28
  → cultivateNum = evolvePhase*1000 + level
  → 档位：0（<1001）/ 1（<2001）/ 2（<2060）/ 3（>=2060）
```

- `PlayerData` 地址**复用奖杯探针**的 `TROPHY_PLAYER` / `trophy.txt` 缓存与 `locate_player_data`，不另扫一遍堆；
- 字典布局与 `read_trophy_map` 同一套：`entries@+0x18`、`count@+0x20`、条目 stride `0x18`（key@+8 / value@+0x10）；
- 只读：`OpenProcess(PROCESS_VM_READ)` + `ReadProcessMemory`，不写游戏内存、不注入、不挂钩子。

## 3. 前端行为

- 设置浮窗新增一组「棋子默认档位」，一行「按我的养成初始化」+ 按钮；按钮在 `chessInitBusy` 时禁用并显示「读取中…」；
- 读成功后，按棋子图鉴里出现的全部 `charId` 建一份完整 map：box 里有的用读到的档位，没有的写 `0`；不在图鉴里的手工键（DIY / 旧赛季）原样保留；
- 走既有 `save_chess_bonus` 落盘 + 广播 `chess-bonus`，两个窗口同步；
- 状态行只报结果：`已写入 N 名 · 未持有 M 名按无加成`；失败写 `读取失败：…`，**不写配置**；
- 逐人下拉仍是最高优先级：初始化之后手动改某一名，仍然走 `setChessBonus` 覆盖这一名。

## 4. 边界与失败

- 游戏没开 / 没提权：`player_chess_tiers` 返回错误（`没找到 Arknights.exe` / `打不开游戏进程（要提权）`），界面只显示失败，不改 `config.chessBonus`；
- 还没定位到 `PlayerData`：`没定位到 PlayerData（先等奖杯探针读完 / 进一次游戏）`；
- `m_charIdInstMap` 布局漂移：读不到 `PlayerCharacter` 时返回错误，不写半份数据；
- 按钮是**显式动作**，不在启动时自动覆盖；用户不点就保持现有 `config.chessBonus` / 缺省 3。

## 5. 验证

- `pnpm type`、`cargo check`；
- `pnpm verify` 新增断言：设置组/按钮/`initChessBonusFromBox`/`api.playerChessTiers`/`saveChessBonus`/Rust 命令注册/ADR-0172 文件；
- 实机：开游戏 → 信息窗 → 设置 → 初始化，确认 `config.chessBonus` 覆盖完整、棋子图鉴逐人档位与游戏内一致；再手动改一名确认仍可覆盖。
