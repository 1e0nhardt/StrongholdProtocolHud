# 卫戍 HUD 实机体检清单

> **结论**：一次对局把「代码写完但还没在真机上见过」的几件事一起验掉：排期、装备归属、道具图标、自战、3 类特训、结算落盘、窗口与热键。工具是临时诊断命令 `dump_live_check` 加脚本 `dev_live_check.mjs`（走 WebView2 CDP）；每段都拿屏幕上的实机画面对，不靠代码推断。

## 前置条件

- HUD 是独立 app（本仓 `stronghold-protocol-hud`）；数据与日志在 `%APPDATA%\com.arknights.strongholdhud\`（`config.json` / `app.log` / `netsniff\` / `matches\`）。
- 必须在**对局中**（备战 R1 起）跑：大厅扫不到本局数据，脚本会打 `phase=idle` +「还没有缓存」。
- 读内存要管理员；抓包要本机有 `python`（没有也能用，只缺开局常量）；静态数据包先导入（`public/` 不入库）。

## 跑起来

```powershell
pnpm data -From ..\arknights_actool\dist-hud-data -AvatarsFrom ..\arknights_actool\dist\avatar   # 首次 / 数据更新后：导入 ≈40 MB 数据包
pnpm data:check                                     # 按 manifest 逐文件校验 sha256
pnpm app:cdp                                        # debug 实例 + WebView2 调试口 9222
pnpm smoke                                          # 冒烟：命令表 / 数据包 / 记录板可见，14 项
node ..\arknights_actool\scripts\dev_live_check.mjs # 对局中途跑（约 10 s）
```

`dev_live_check.mjs` 四件事：`rounds_start` 扫一次（有缓存就点读）；`dump_live_check` 把六段文本打到控制台并存 `.data/live/check-<时分秒>.txt`；抓游戏窗口图 `.data/live/game-<时分秒>.jpg` 判断是否在备战 / 对局；临时打开「对局记录」截 `.data/live/records-<时分秒>.png`，截完还原布局。

## 全局热键（Ctrl+Alt+H = 信息窗）

`hud.rs::spawn_hotkeys` 用 Win32 `RegisterHotKey` 注册在独立线程的消息队列上：HUD 不需要焦点，被游戏挡住、窗口隐藏时都能收到。注册失败（组合被占）时每 **2 s** 重试，占用方一退出就自动抢回，不用重启；占用方可能是同类旧实例（如 `arknights-garrison.exe` 也注册这个组合）。自检面板「热键」一行显示 `已注册` 或 `被占用：Ctrl+Alt+H`。

这颗热键**只切信息窗**（ADR-0099）；实况窗的显隐走应用栏 `hud` 按钮 / 托盘菜单 `hud`，并且游戏不在前台时会自动隐藏 —— 两者都藏起来之后，托盘图标是唯一的入口。

## 六段：判据与已验到的实机结论

| 段 | 判据 | 实机结论 |
|---|---|---|
| ① 排期（ADR-0056） | 混类型 **0**；当前回合的行与权威行一致（`当前回合 == 权威行：true`） | 混类型 0；备战那两拍 `true`；15 = 特异 6 + 3 类各 3 |
| ② 装备归属（ADR-0047 §7） | `carrier > 0` 的装备，`carrier` 等于某只干员的 `inst`；备战区 `carrier=0` | `chess_item_1_06_e_a inst=143 carrier=141 carrierId=chess_char_1_01_a` → `equipSlots` 存的是**实例 id** |
| ③ 道具图标（ADR-0047 §7） | 格子是「图标 + 右下角阶数」，不裁边、不写名字（看记录板截图） | 紧跟干员、金色实线（装上）、阶数右下、无名字（虹彩活血饮料） |
| ④ 自战（ADR-0048） | `read_self` 的三个数不是 0/0，且与屏幕上的自战结果一致（`SelfBattleRoundStatus` 地址 + `0x10~0x48` 原始字） | 「应出」= Σ 排期 + 悬赏档（R3/4/9/11）；已杀 / 已漏读不到（这一版没实例化 `SelfBattleRoundStatus`，ADR-0048 §6/§7） |
| ⑤ 3 类（ADR-0042） | 前 3 类与屏幕上那三类一致；15 回合 = 特异 6 + 3 类各 3 | 隐匿 / 频次 / 飞行；特异 6 个回合落在 R2/R4/R5/R8/R10/R13 |
| ⑥ 排期字典宿主（ADR-0057） | 字典按回合给出行 | 尚未接入：「按类名扫」不成立（元数据区间里出现 470 万个「类」）→ 用 `script.json` 的 TypeInfo RVA + 模块基址拿精确类指针 |

⑥ 的路径：找 `AutoChessGameManager`（值等于 DataCenter 地址的槽 − `0x38`）→ `levelEnemyManager@0x78` → `m_roundEnemyData@0x18`；`m_allBattleLevelIds@0x20` 给出「回合 → 关卡 id」。

## 独立 app 之后的验收项（阶段 5）

| # | 看什么 | 算过的标准 |
|---|---|---|
| 1 | 自检各行 | 提权要有（读内存需管理员）；没有 Python 也能用，但抓包那行是红字 |
| 2 | 开局 60 秒内 | 模式 / 3 类 / 首领 / 10 条禁用盟约 / 战场 都认到（`300` 那条线） |
| 3 | 15 回合排期 | 随进度更新；漏怪 / 应出对得上 |
| 4 | 悬赏 | 6 张候选 + 「谁选了第几张」 |
| 5 | 结算落盘 | `matches\match-*.json` 出现且只出现一次 |
| 6 | 窗口 | 实况窗整窗透明、一直收鼠标（点它不会点到游戏，`focusable:false` 不抢焦点）；**按住首卡块头（`本局首领`）拖得动**，右边箭头只折叠不拖窗（ADR-0098）；信息窗拖边框改大小、重启后尺寸位置都在；两窗不重叠；`Ctrl+Alt+H` 只切信息窗；应用栏 `hud` 切实况窗、`最小化` 收进托盘、点托盘左键回来；**切到别的窗口 → 实况窗自己藏，切回游戏 → 自己出来**（ADR-0099）；`✕` 退出进程 |
| 7 | 老配置迁移 | 首次启动后本局记录 / 实况窗位置与面板时代一致（从 `com.arknights.garrison\config.json` 导一次；旧的布局 / 宽度字段不再有意义） |

## 注意事项

- `dump_live_check` / `dump_data_center` / `dump_round_rows` / `dump_rt_players` 是**临时诊断**命令，校准完要删；`verify_hud` 钉着它们的注册，删时一起改断言。
- 脚本会临时切到「对局记录」的历史视图，结束前还原；中途被打断就在信息窗里点「‹ 返回本局」。
- 旧目录不自动迁移：`netsniff\scene.json` 重新抓一局就有；`matches\` 历史留在 `com.arknights.garrison\`，需要就手动复制。


