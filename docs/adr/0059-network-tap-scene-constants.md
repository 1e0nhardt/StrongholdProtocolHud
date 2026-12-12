# ADR-0059：开局常量改由网络旁路取（`300 AllStateSyncDn`）

> **决定**：HUD 的 6 项开局常量（`modeId` / `bossId` / `hiddenBossId` / `bannedBonds` / 3 类特训 / 战场编号）改从明文 TCP 6101 上的 `300 AllStateSyncDn` 解，内存与 OCR 降为后备。

## 1. 需求

把 `300` 解析出来接上，替换那 6 项开局常量，并删掉 OCR 的盟约盘子和首领匹配整条链；OCR 链本身暂留为最后一档后备（见 §6）。

## 2. 背景：这批数据原来的来源大多不可靠

| 数据 | 旧来源 | 问题 |
| --- | --- | --- |
| 禁用盟约 10 条 | 内存 `SceneGameData` + OCR 圆盘（`planBondProbes` → `resolveBondDiscs`） | OCR 受缩放 / 遮挡 / 滚动影响，还得用户点「识别」、滚着多按几次补齐 |
| 首领 / 隐秘核心 | 内存 `bossId` + OCR `matchBoss`；还有「普通 + 7 = 隐藏」的推断 | 认错一个整局都错 |
| 本局 3 类特训 | 从 15 个回合的类型凑齐 3 类（`pickedTypesOf` 要求 `length === 3`） | 开局前几回合凑不齐时 HUD 上根本没有这 3 类 |
| 战场编号 | 数堆里 `level_act3autochess_mNN` 字符串的出现次数 | 全 HUD 最脏的启发式：「上一局残留只会变少」 |
| `modeId` | 写死「同盟·终极」 | 换模式就错 |
| 种子 `stageSeed` | 内存 | 要靠扫堆 |
| 4 人名单 + 策略 | 内存 `StaticScenePlayerData` | 源码注释自承「上一局那 4 份还活着，会污染重扫」 |

服务端在**匹配成功那一刻**就全给了，不是「进对局之后」：实机取证于 2026-11-28，三局 `300` 里的 `sceneDetail.state` 都是 **1（`LOADING` 载入中）**、`round = 1`，而内存第一次读到 `state = 3 备战 / round = 1` 是 **62 秒之后**（00:10:38 → 00:11:40）。时序是：匹配成功 → 建 6101 连接 → 下发 `300` → 选策略屏 → 进 R1 备战。

## 3. 协议事实

对局连接是明文 TCP **6101**，帧格式 `[u32 BE 体长][u32 BE 消息号][体]`。`300 AllStateSyncDn` 约 36 KB，结构：

```
u16 count=4 ── 4 名玩家
   uid(string) index(varint) squad(List, ~84 枚)
   bandId(string) cardInfo(10 字段) autoChessSkin(string)
   bannedUnits 的头两格：u8 + string（语义未定，见 §6）
   bannedUnits: u16 n=10 × ( bondId(string), u16 m, m × u16 chessIdentifier )
sceneDetail(AutoChessBattleSceneStatus, 1111 字节)  ← 只解头 4 字段
enemyTypes: u16 3 + ELEMENT / TIMES / REBORN          ← 钉在体末尾
```

实测那一局（游戏内已核对）：`mode_multi_abyss` / `act3autochess_m03` / `boss_7`（隐秘 `boss_14`）/ seed `225549526` / 10 条禁用盟约 / 四个 `bandId`（`band_substitute` `band_survive` `band_clementia` `band_damaztic`）/ 每人禁用干员 **77 / 77 / 78 / 80** 枚。

「禁用干员」顺带解决：`bannedUnits` 是服务端每人一份直给，不用从被禁用的盟约里推断。

## 4. 为什么不用 pktmon

| 路径 | 结果 |
| --- | --- |
| `pktmon start -m real-time` | 只有 tcpdump 风格的摘要（IP / 端口 / Flags / seq），**没有 payload**，接不上协议解析 |
| `pktmon start -f x.etl` | ETL **预分配 16 MiB**、**停止才刷盘**；抓包进行中复制一份出来 `etl2pcap` 出 **0 个包**（stop 后才 32 KB 真数据） |
| Windows raw socket + `SIO_RCVALL` | 拿到完整 payload（能读到 `HEAD / HTTP/1.1`），**零驱动、只要管理员** |

取第三条。代价：只看得到**本机收发的**包（游戏就在本机，够用），不支持 loopback。权限门槛没变差：读游戏内存本来就要管理员。

## 5. 接线

Rust `src/netsniff.rs`：独立线程 → raw socket → 按 `(src,sport,dst,dport)` 重组 TCP（seq 乱序用 `pending` 兜）→ 断帧 → 只要 `id == 300` 就解 → `Mutex<Option<NetScene>>`。命令 `net_start` / `net_stop` / `net_state`，**不并进 `rounds_*`** —— 它是另一条数据线。

前端三级来源：

```
抓包（300）  →  内存（SceneGameData / LevelData）  →  OCR（识别按钮，兜底）
```

`modeId` / `bossId` / `hiddenBossId` / `bannedBonds` / 3 类特训 / 战场编号都按这个顺序取；抓包那一路没有值时自动落到原来那条，没抓到包也不会比以前更差。

**开抓的时机**：HUD 一打开就开（`hud-opened` + 挂载时），不等用户点「启动」。`300` 只在匹配成功 / 重连那一刻发一次（`sceneDetail.state = 1` 载入中），等用户想起点按钮时那一帧早就过去了。抓包本身很轻（只收本机包）。

### 5.1 流识别：不按端口过滤

6101 是在匹配成功、分到对局服之后才建的；匹配 / 选策略那一段还连着匹配服（实测 `47.117.183.177:6001`）。对局服实测两局是 `106.14.87.204:6101` 与 `139.224.113.72:6101`：**端口稳、IP 每次变**。所以 `parse_tcp` 不按端口过滤，改成「先都收、再按帧头形状认」（`Stream::guess_ours`：`[u32 体长][u32 消息号]`；TLS 的 `17 03…` 当长度是 3.8 亿、HTTP 的 `GET ` 是 11 亿，都会被 `MAX_BODY` 挡掉）。

### 5.2 多网卡：每张网卡一个抓包线程

用 `GetAdaptersAddresses` 枚举**每张网卡各开一个抓包线程**，`RUNNING` 由最后一个退出的线程归零。不能靠 `connect(8.8.8.8)` 让内核挑出口 IP：同一台机器上以太网 `192.168.1.60`（游戏走这条）、WLAN `192.168.1.13`、Radmin `26.190.146.216` 的默认路由 metric 都是 0，挑到哪张不确定 —— 绑到 WLAN 时整局一帧都没有，而线程一直写着「运行中」。`0.0.0.0` 不可用：`SIO_RCVALL` 直接拒（必须绑具体接口）。

## 6. 未定

1. **`bannedUnits` 前两格**（`u8` + `string`）：`BannedUnit` 在字段表里只有 `bondId` / `chessIdentifier` 两个字段，但这 17 字节确实在 `bannedUnits` 的 Read 里 —— 实测 P1 是 `13 + "ac_n_initial"`、其余三人是 `0 + "ac_s_closur"` / `"ac_n_iron"`。语义未定，Rust 侧原样跳过、不当已知。要定需要反汇编 `AutoChessBattlePlayerStaticInfo.Read`。
2. **`sceneDetail` 的 1111 字节**：只解了头四个字段（`obUidIndex` / `state` / `round` / `forceEndTs`，与 `302` 同源），其余是 `runtimePlayers` / `preparationStatus` / `selfBattleInfos` 等，解开的收益和 `302` 是同一份。
3. **OCR 链没删**：只把优先级降到最后；删或留，等实机确认抓包稳定后再定。
4. **`enemyTypes` 从体末尾倒着找**（`u16 n` + n 个全大写串）：够稳（钉在结尾），但严格说是「形状匹配」而不是「按字段顺序读到」。`sceneDetail` 解开后应换成按顺序读。

## 7. 验证

| 项 | 结果 |
| --- | --- |
| 真帧回归（`.data/capture/frame300.bin`，36,902 B） | `cargo test` 里 `真帧_300_解得对` 全项通过（含 4 名 `bandId`、每人 10 组、禁用干员合计 > 50 枚） |
| 断帧 / 半帧 / 乱序 | `netsniff::tests` 另外 3 项通过 |
| 抓包管道能不能起来（提权跑 `examples/net_probe`） | `跑=true`、无 `lastError`；没有对局时 `流=0` 属正常 |
| 前端 | `vue-tsc --noEmit` 干净；``pnpm verify`**（含新增 / 改写 8 条断言） |
| 端到端（进局 → HUD 显示） | 未做，见 §6 |

## 8. 只读边界

**不伪造上行、不改包、不阻断**。伪造 `315`（刷新商店）/ `317`（买棋）是改游戏，性质和「读」完全不同 —— 与 ADR-0042 的「不写游戏内存、不注入、不挂钩子」是同一条线。

## 9. 出怪排期不在任何网络包里

三条独立证据：

1. **`802` 的 2100 字节逐字节解释完了**：93 个 `u16 len + UTF-8` 串共 1240 B（`mode_multi_abyss` / 3 类 / `boss_4` / 4 个玩家块 / 房间码 / `ip:port` / token / uid→`band_*` 映射 / 末尾 `act3autochess_m10`），剩下 860 B 是 **4 个玩家 × 10 条盟约**，每条前面那串 `u16 count + count × u16`（`0009 00 7400 7800 …`）。**零余量**。
2. **6001 全通道**（4 局完整日志）按 id 统计体长：除 `802`（2100–2166 B）外，最大的只有 `810` **125 B**、`5` 93 B、`616` 65 B，其余 ≤ 13 B。排期要 15 回合 × 每回合数只，塞不进 125 B。
3. **`300` 也没有**：7 份 `300-raw-*.bin`（37–40 KB）扫 `enemy_[a-z0-9_]{2,40}`，**6 份 0 命中**；唯一命中的那份只有 `enemy_1158_divman` / `enemy_9007_acelem` 两个真 id（其余 `enemy_10` / `enemy_15` 是短串误撞），而一局排期是 **60–200 行**。同配置同 seed 的字节 diff（`m05` / `seed=110262130` 两局）：只 **7.0%** 字节相同，相同的最大块 728 B 是**干员皮肤 / 模组配置表**（`chess_char_4_19_a` / `uniequip_002_*` / `char_*@summer#7`），不是排期。

**所以排期是客户端本地算的**：服务器只下发**输入**（`stageSeed` / 战场 / 首领 / 3 类 / 盟约），客户端用本地规则表 + PRNG 生成 `List<RoundEnemy>`。这也解释了排期为什么要「进作战才建」—— 对象在进作战那一刻才被创建。

边界：

- 想「比 `300` 更早」或「不靠内存」拿排期，**抓包这条路走不通**，不是还没找到包，是包里根本没有。
- 排期唯一来源是内存里 `AutoChessBattleSceneData` 下的 `List<RoundEnemy>`（`type@0x10` / `key@0x18` / `action@0x20` / `count@0x24` / `round@0x28`）。
- 要「更早」只有一条路：**自己复现客户端的生成器**（seed + 配置 + 规则表），成本等同重写一份关卡生成逻辑且极易和真值对不上 —— 读内存拿现成结果更稳，不做。

副产品：`300` 里那段 728 B 的干员皮肤 / 模组表是**同版本客户端全局相同**的，说明 `300` 的大头是玩家数据（每局不同），不是配置。

### 9.1 `300.stageSeed` 与内存 `stageSeed` 不是同一个种子

`300` 解出的 `stageSeed = 24555769`，而内存 `SceneGameData.stageSeed = 2044811915`（落盘文件名与 `stageSeed` 字段用的都是后者）；另一局是同形的一对：`1721012844` vs `226789990`。两者是两个不同字段：`300` 那份是服务端下发的「关卡随机种子」，内存那份是客户端 `SceneGameData` 里另一个 32 位值。

- **两条链路各自自洽**：`bounty.json` 的种子闸门比的是 `300` 的种子（`NetScene.stage_seed`），记录本 / `saved-seeds.tsv` / 自动扫描去重用的是内存那份 —— 不要跨链路比。
- 跨链路比对会「永远不相等」，看起来像「抓包和内存不是同一局」，其实一直是同一局。
- 真要统一成一个键，得先确认内存那份到底是什么（客户端 RNG 的另一个输入？），现在**不猜**。
