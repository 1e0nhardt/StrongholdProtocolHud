# ADR-0171：网络旁路改走进程内的 Rust raw socket —— 根因是防火墙的「按程序入站放行」

> **决定**：HUD 的网络采集从 Python 子进程（`net_capture.py`）换到进程内的 Rust raw socket（`netsniff.rs` 里那套线程）；**落地时必须同时做两件事**：给 HUD 自己的 exe 加一条 Windows 防火墙入站放行规则，并在自检里加「上行 > 0 且下行 = 0」这条判定。

## 1. 为什么

2026-11-27 留下的结论是「Rust 的 raw socket 只收到出站（`上37:下0`），Python 能收双向」，于是采集端被换成了 Python 子进程（ADR-0059 / ADR-0060 §6.4 把「回到纯 Rust」挂成未定项）。2026-12-11 用探针逐层复现后，真实情况是：

**`SIO_RCVALL` 的入站副本要过 Windows 防火墙的「按程序放行」；程序没有入站规则时，入站 TCP 全丢，入站 ICMP 因为走系统内置的「核心网络」规则反而能收到。**

- `python.exe` 身上有历史遗留的入站放行规则（以前弹框时点过「允许」，`Query User` 那两条），所以它能收 —— 当年的对比从一开始就不是同一条件；
- Rust 侧没有规则，所以入站 TCP 恒为 0。换 `recvfrom` / 调缓冲区 / 调超时全都不会有用，包在进 raw socket 之前就被拦了。

同一个根因对**现在的 Python 采集端也成立**：换一台没被弹过框的机器，`python.exe` 没有规则，`300` 一样收不到，表现就是「HUD 盯一局，开局常量一个都没有」。所以这条修的是产品本身，不只是「换个实现语言」。

## 2. 证据：三个 A/B（同一台机、提权、同一时刻）

探针自己发起 TCP 连接，再用 raw socket 看「我这条连接的下行包收到了没有」——判据自证，不依赖游戏。

| 条件 | 入站 TCP | 入站非 TCP | 自测连接收到下行 |
|---|---|---|---|
| Rust 探针，**没有**防火墙规则 | **0** | 33–129 | 0/15 |
| Rust 探针，**加一条**入站放行规则 | **518** | 609 | 10/15 |
| 同一 exe，**删掉**规则再跑 | **0** | 33 | 0/15 |
| Python 标准库（有历史规则） | 401–539 | — | 10–16 / 15–22 |
| `ctypes` 在 `python.exe` 里逐字复刻 Rust 的调用 | 401 | — | 10/15 |

最后两行是关键：**同一串 winsock 调用，在 `python.exe` 里就有 401 个入站 TCP**，与「Rust 语言」无关。

探针在 `scripts/rcvall_probe.rs`（Rust）、`scripts/rcvall_probe.py`（Python 对照臂）、`scripts/rcvall_ctypes_probe.py`（逐字复刻 Rust 调用的 Python 臂），只做诊断、不进产品。

## 3. 已经排除的假设（别再来一遍）

以下每一项都单独跑过，全部**不是**原因：

| 假设 | 结果 |
|---|---|
| `recv` / `recvfrom` 的差别 | 都 0 |
| `SO_RCVBUF` / `SO_RCVTIMEO` | 设与不设都 0 |
| 阻塞 / 非阻塞（`FIONBIO`） | 都 0；Python 阻塞模式（`timeout=None`）照样能收 |
| `recvfrom` 的地址缓冲传 NULL / 真缓冲 | 都 0 |
| `WSASocketW(WSA_FLAG_OVERLAPPED)` | 0 |
| 内嵌清单（`requestedExecutionLevel`） | 补上清单后仍 0 |
| 数字签名 | `python.exe` 本身就没签名，所以不是它 |
| exe 所在路径（`%TEMP%` / 仓库目录） | 都一样 0 |
| 多进程抢 `RCVALL`（HUD 的采集端同时开着） | Python 臂在同一条件下照样能收 |
| 嗅自己发起的连接 vs 嗅别的进程的连接 | 都 0 |
| 火绒的 NDIS 过滤驱动 `hrndis6` | **解绑后（`Enabled=False`）仍 0** —— 火绒被冤枉 |

## 4. 决定

### 4.1 采集层回到 Rust

`netsniff.rs` 的 raw socket 线程（`thread_main` / `parse_tcp` / `Stream` / `decode_300`）是**唯一的采集层**：每张本机 IPv4 一个 socket、`bind` + `SIO_RCVALL`、按 `(src,sport,dst,dport)` 拼流、断帧，解 `300` / `302` / `332` / `337` / `369` / `802`，并负责 `scene.json` / `ended.json` / `stats.json` / `bounty.json` / `leaks.jsonl` / `match-*.jsonl` 的落盘与生命周期。

旧的 Python 采集端（`assets/net_capture.py`，1,239 行）连同 `CAPTURE_PY` / `start_python` / `py_compile` 自检 / `python_version()` 与自检里的 Python 行一起删除；`verify` 钉住「文件不存在、源码里不再出现这几个名字」，防止回潮。

**结束判定**（服务端不发结束消息，只能从「多久没包」推）挂在统计线程里，每 5 s 一拍，两条判据取先满足的那条：① 本轮在对局端口上见过包 → 距上一包 120 s；② 没见过包（进程是在对局中途 / 结束后才起来的）→ 退回用 `scene.json` 的年龄。没有②的话，中途重启后这一局永远不会被判结束，`scene.json` 会一直挂在盘上。

### 4.2 防火墙规则是这条件的一部分，不是优化

**没有规则 = 静默失效**，所以规则必须随安装或首次提权启动一起落地：

```powershell
netsh advfirewall firewall add rule name=StrongholdHUD-NetTap dir=in `
  action=allow program="<HUD exe>" enable=yes profile=any
```

规则名用 ASCII（`StrongholdHUD-NetTap`）：`netsh` 的中文参数走系统代码页，中文规则名在不同区域设置下不稳。规则是**按程序**的，做不到只放 `6100`/`6101`（raw socket 没有端口可匹配）。实现见 `netsniff.rs::ensure_firewall_rule`（先删再加：debug / 安装版的 exe 路径不同，比对 `netsh` 的中文输出不可靠）。

### 4.3 自检兜底

`self_check` 已经有「绑定地址 / 包数 / 上行 / 下行」。加一条判定 `netInboundBlocked`：**上行 > 50 且下行恒 = 0** → 自检面板明说「入站包被拦：抓包收不到下行」。上行 ≈ 0 时不下结论（大厅里本来就没有对局流量），所以不会在大厅误报；一旦有下行就自动解除。这条对没加规则的机器、对规则被安全软件拦掉的情况都能立刻说清，不用再让人盯一局。

### 4.4 移植时必须守住的几条编码口径

前三条是这次用**真实抓包样本**对出来、错一条就整帧错位的：

| 字段 | 口径 |
|---|---|
| `300.stageSeed` | **固定 4 字节**的 varint（低 7 位一组、**不看最高位停止**）。按变长读时，第 4 字节高位为 0 的样本碰巧也对，所以这个坑极难在旧样本上复现 —— 必须留一份「高位为 1」的真帧做回归 |
| 本局 3 类特训 | 候选集是 **8 种**（`ELEMENT` / `TIMES` / `REBORN` / `FLY` / `INVISIBLE` / `CRITIC` / `REFLECTION` / `DOT`），一局只抽其中 3 种；写死成前三种会把另外五种整组丢掉 |
| `300.enemyTypes` / `802` 的各项 | 都是**形状扫描**（`u16 长度 + UTF-8`），不是按偏移读 —— `802` 里 `u32`/`u16` 混排、宽度没钉死 |
| `802` 给不了的 | `hiddenBossId` 与 `stageSeed`：这两个只能等 `300`（种子留 0 也就不会触发自动开扫） |

## 5. 边界

不变：**只读** —— 不伪造上行、不改包、不阻断（与 ADR-0042 的「不写游戏内存、不注入、不挂钩子」同一条线）。加防火墙规则只影响 HUD 自己这个进程的入站放行，不改系统全局策略、不动别的程序。

## 6. 未定 / 风险

1. **用户拒绝或安全软件拦规则**：安装器加规则可能被拦或被用户取消。§4.3 的自检要能把这种情况说清；是否提供「手动加规则」的引导文案，等实际遇到再定。
2. **规则范围宽**：程序级入站放行等于「任何入站连接都能到这个进程」。HUD 本身不监听端口，风险面小，但这是安装器要如实告知的一件事。
3. **一局 160 万包、没有 BPF**：raw socket 把整机的包都拷进用户态（`stats.json` 实测一局 `pkts = 1,634,737`，真正相关的 12,108）。现在的 Python 采集端也是这么跑的，Rust 只会更快；但这是这个方案的固有成本，换来的是零驱动、零外部运行时。
4. **绑单网卡**：每张网卡一个 socket 是现成的（ADR-0059 §5.2），失败面是「绑错网卡就整局没有」；自检里「绑定地址」那一格要保留。
5. **收尾**：旧采集端已删除，`start()` 只剩 `start_rust`。剩下的只有**实机一局**确认 `300` / `302` / `337` / `802` 都照常落盘、`down > 0`、防火墙规则自动出现 —— 其中 `302` 是唯一没有真实样本验过的解码器（失败会留 `302-raw-*.bin` 与 `last_error`）。

   已全部搬进 Rust：`300`、`302` / `332`（悬赏候选）、`337` / `369`（自战漏怪）、`802`（选策略屏的本局信息）、`match-6001-*.jsonl`（匹配服逐帧取证）、`scene.json` / `ended.json` / `stats.json` 的落盘与生命周期、防火墙入站规则。Python 采集端已经没有独占能力 —— 删它只差实机确认。

## 7. 验收

- `scripts/rcvall_probe.rs` 在本机复现这张表：无规则 `下行=0`、加规则 `下行>0`、删规则回 `0`；
- **真帧回归**：`.data/capture/frame300.bin`（38,760 B）与 `.data/capture/frame802.bin`（2,134 B）来自同一局，两条测试分别钉住 `300` 的 13 个字段与 `802` 的模式 / 战场 / 首领 / 3 类 / 10 条盟约 / 4 个 uid，期望值都取自旧采集端对同一份输入的输出。两份样本都在 `.data/`（不进库）：干净检出上这两条测试自动跳过；
- **实机一局（2026-12-11 19:41–20:20）**：`up=6614 / down=7104`、`frames=8399`、`syncs=1`、`bountySyncs=3`、`lastError` 空。`300` 解出 `act3autochess_m02` / `boss_11` / 隐秘 `boss_15` / seed `232967439` / 3 类 `REBORN,DOT,FLY`；`302` 解出 R11 的 6 张候选与 3 条 picks（`spId=bounty_hunter_12`、seed 对上）；`802` 提前写出的模式 / 战场 / 首领与 `300` 逐项一致；`337` 连续写 `leaks.jsonl`；匹配服取证 `match-6001-*.jsonl` 118 行；结束判定在 120 s 后写出 `ended.json` 并撤掉 `scene.json`；
- `cargo test --lib netsniff` 全绿；
- `pnpm type` / `pnpm verify` / `pnpm smoke` 通过；`pnpm docs:index` 刷新索引。
