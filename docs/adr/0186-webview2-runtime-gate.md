# ADR-0186：启动前检查 WebView2 运行时 —— 缺了就一句话再退出

> **决定**：安装器保持 `downloadBootstrapper`（缺运行时自动补，包体不变）；`main.rs` 在提权闸之后
> 加**第二道启动闸** —— 读 WebView2 客户端的注册表 `pv`（与 NSIS 安装器同一条键、同一个顺序），
> 读不到再兜一层文件系统；都没有就 MessageBox 说明原因，然后以退出码 1 退出。

## 1. 为什么

三个窗口都是 WebView2 建的。运行时缺失时 `tauri::Builder::build()` 直接失败，我们的
`.expect("error while building tauri application")` 会 panic，而 release 版
`windows_subsystem = "windows"` 把 panic 输出吞掉 —— 用户看到的是：

```
双击 exe → 弹 UAC（清单 requireAdministrator）→ 什么窗口都没有
```

ADR-0185 的前端兜底救不了这一层：HTML 都还没渲染。而这条路径**真实存在**——
release exe 是可以直接双击跑的（本仓自己的实测一直是这么起的，绕过安装器），
绿色分发 / 拷贝给朋友都是这种用法。

## 2. 判据：与安装器同一口径

| 顺序 | 位置 | 说明 |
|---|---|---|
| ① | `HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-…}` 的 `pv` | x64 机器的系统级安装（本机就装在这） |
| ② | `HKLM\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-…}` 的 `pv` | 32 位机器 |
| ③ | `HKCU\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-…}` 的 `pv` | 用户级安装 |
| ④ | `<ProgramFiles(x86)>\Microsoft\EdgeWebView\Application\*\msedgewebview2.exe` | 文件兜底（固定运行时 / 绿色安装） |

- 前三条的键与顺序**照抄 NSIS 脚本**（`webview2.nsh`）：安装器怎么判「装没装」，启动就怎么判，
  不会出现「安装器说装过了、启动又说没有」；
- 值为空串也算「没有」（注册表里存在不等于可用）；
- 只读注册表与文件是否存在，**不启动任何子进程、不碰游戏内存**。

## 3. 安装模式为什么还是 `downloadBootstrapper`

| 档位 | 安装包 | 联网 | 取舍 |
|---|---|---|---|
| `skip` | 62 MB | 不需要 | 缺运行时就是静默坏，不选 |
| **`downloadBootstrapper`（本版）** | **62 MB** | **装的时候要联网** | 缺运行时自动补；失败会 `Abort` 整个安装，不会装出坏包 |
| `embedBootstrapper` | +1.8 MB | 仍需要 | 只省下那 2 MB 下载，运行时本体照下，收益太小 |
| `offlineInstaller` | +127 MB（≈189 MB） | 不需要 | 留给「离线 / 内网 / 精简系统」人群，单独出一个大包 |
| `fixedRuntime` | +180 MB | 不需要 | 能钉死浏览器版本，但要自己维护 `.cab`，对这个体积的工具不划算 |

判据：目标人群是《明日方舟》PC 玩家（必然联网）；Win11 预装运行时、Win10 自 2022 年起随 Edge 分发，
缺的是 LTSC / 精简镜像那类少数；而失败是**明确失败**（安装器 abort），不是静默坏掉。
所以主发包维持 `downloadBootstrapper`，缺运行时的那条缝由 §2 那道闸兜住。

## 4. 上屏

- 缺运行时：`MessageBoxW`（错误图标 + 置顶 + 前台），标题「卫戍 HUD · 缺少运行时」，
  正文说清「缺什么」与「安装包会自动补 / 直接跑 exe 要本机已装」；
  这是**启动期唯一的通道**，不受 ADR-0063（界面文案只留状态与数据）约束 —— 那时还没有界面；
- 自检面板多一行「运行时」：显示本机 WebView2 版本（渲染类问题先看这一格），
  数据来自 `self_check.webview2`。

## 5. 后果与边界

- 直接双击 exe 的失败从「静默无反应」变成「一句人话 + 退出码 1」，事后 `app.log` 里有一行
  `启动失败：本机没有 WebView2 运行时 …`；
- 走安装包的用户感觉不到这道闸（安装器已经装好了）；
- 装包时仍需要联网 —— 这条要在发布说明里写清（离线用户改用 `offlineInstaller` 变体）；
- 顺手清掉了 `instance::Paths.log`：ADR-0184 之后两条日志入口都走 `Paths.dir`，那个字段没人读了。

## 6. 验收

- `cargo test`（需管理员）：三态判定（注册表任一处 / 文件兜底 / 都没有，含空串）；
- `pnpm verify`：钉住「第二道闸在 `main.rs` 里排在 `boot_plan()` 之前」「注册表三条键与 GUID
  和 NSIS 脚本一致」「自检带 `webview2`」「MessageBox 走 Win32、不依赖 Tauri」；
- 实机（2026-12-12，debug 构建）：
  - 只把注册表 GUID 常量改成一个不存在的值 → **仍正常启动**（文件系统兜底认出了本机那份运行时，
    `app.log` 里没有任何失败行）—— 正说明两重判据是叠着的，不是只有注册表一条；
  - 再把兜底路径 `EdgeWebView` 一起改掉 → 进程停在标题为 `卫戍 HUD · 缺少运行时` 的对话框上
    （1.2 s 时枚举顶层窗口抓到该标题，进程保持存活 = 模态阻塞），`app.log` 写了
    `启动失败：本机没有 WebView2 运行时（一个窗口都建不出来）→ 提示后退出`；
  - 两处恢复后：`cargo test` 124 项通过、`pnpm smoke` 23 项通过。
