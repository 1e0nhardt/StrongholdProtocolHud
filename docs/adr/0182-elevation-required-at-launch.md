# ADR-0182：提权改成「启动即要管理员」—— 双击弹 UAC，拿不到就退出

> **决定**：exe 的应用清单里直接写 `requireAdministrator`，并由 `build.rs` **显式接上**（此前那份
> `app-manifest.xml` 从没被读过）；`main.rs` 第一件事是一道启动闸 —— 万一进程还是没提权，写一行
> `app.log` 然后以退出码 1 退出，不留一个「一行数据都读不到」的空窗口。同时把从面板抄来、
> **从未接线**的计划任务静默提权整套删掉，卸载器补上删防火墙规则。

## 1. 为什么现在要动

`app-manifest.xml` 里一直写着 `asInvoker`，而 `build.rs` 只调了 `tauri_build::build()` ——
它用的是 **tauri-build 自带的**那份 `windows-app-manifest.xml`（只有 Common-Controls 依赖、
没有 `requestedExecutionLevel`，等价于 asInvoker）。所以仓里这份清单是**死文件**：

- 2026-12-12 实测：改动前的 release exe 里**搜不到** `requestedExecutionLevel` 这个串；
- 同一个 exe 里能搜到 `Microsoft.Windows.Common-Controls` —— 那是 tauri-build 默认清单给的。

后果是「提权」完全靠人：右键「以管理员身份运行」，或在自检里点「以管理员重启」。
而实际行为是（2026-12-12 实机启动 release 包）：

| 事件 | 结果 |
|---|---|
| 非管理员启动 | 窗口照常画出来，worker 一拍就 `err`；抓包建不了 raw socket；防火墙规则加不上 |
| 看板状态 | 停在「未提权」，悬停指路「设置 → 静默提权」—— **那个设置项根本不存在** |

用户 2026-12-12：「提权改成，启动程序时弹出，如果失败直接退出。」

## 2. 清单：requireAdministrator + 真的接上

| 位置 | 之前 | 现在 |
|---|---|---|
| `src-tauri/app-manifest.xml` | `asInvoker`（且没被任何人读） | `requireAdministrator` |
| `src-tauri/build.rs` | `tauri_build::build()` | `WindowsAttributes::new().app_manifest(include_str!("app-manifest.xml"))` + `try_build()` |

- `println!("cargo:rerun-if-changed=app-manifest.xml")`：改清单必须重编，否则又是一个「改了没生效」；
- 清单内容与 tauri-build 默认那份的差别只有 `trustInfo` 一段（Common-Controls 依赖一模一样），
  所以换成自己的不会改变控件 / DPI 行为；
- **清单必须纯 ASCII、也不能带 `<?xml ?>` 声明**：`tauri-winres` 把清单编成 RC 字符串资源
  （每行 `" … "`），非 ASCII 会被转成系统 ANSI 代码页（本机 936）的字节，而 Windows 按 UTF-8 解
  RT_MANIFEST —— 于是双击直接报「应用程序的并行配置不正确」，**连 UAC 都弹不出来**；
  同一个 writer 还会在每行前后各加一个空格，`<?xml` 因此落不到文档最前面，声明反而是非法的。
  所以清单里不写中文注释（来龙去脉写在 `build.rs` 与本文），`pnpm verify` 钉住「清单里每个字节都 < 0x80」；
- 验证方式：编出来的 exe 里能搜到 `requestedExecutionLevel level="requireAdministrator"`；
  更可靠的是把 RT_MANIFEST 资源抠出来看 —— 它是合法 UTF-8 的 XML 才说明这一步做对了。

## 3. 启动闸：拿不到就退出

- `main.rs` 第一句 `stronghold_hud_lib::require_admin_or_exit()`，**在单实例判定之前** ——
  非提权进程连心跳都不该写，更不该被人当成「已有实例在跑」去发唤醒请求；
- 闸的逻辑只有一句 `win::is_elevated()`；为 false 时 `log_boot` 记一行，然后 `std::process::exit(1)`；
- 拒绝 UAC 时 Windows **根本不会启动进程**，走不到这个闸 —— 这一层兜的是「清单没生效 /
  被别的启动器剥掉权限」那种角落。留一个什么都读不到的空窗口，比明确退出更糟。

## 4. 删掉：静默提权与「以管理员重启」

| 删掉的东西 | 位置 |
|---|---|
| 4 条命令（`is_elevated` / `restart_as_admin` / `silent_elevation_status` / `setup_silent_elevation` / `uninstall_silent_elevation`） | `lib.rs` 命令表 + `api.ts` |
| `schtasks` / `run_elevated` / `relaunch_elevated` / `task_exists` / `create_task_elevated` / `delete_task*` / 任务 XML 模板 | `win.rs`（整块，含 `ShellExecuteW` 导入） |
| 自检面板的「提权」行与「以管理员重启」按钮 | `HudSelfCheck.vue` |
| `self_check` 里的 `elevated` 字段 | `lib.rs` / `api.ts` |
| 两处指向不存在设置项的文案（看板「未提权」悬停、内存线的 OpenProcess 失败提示） | `liveRounds.ts` / `memrounds.rs` |

为什么整套删而不是留着：这套是拆仓时从面板整块抄来的，**从来没有调用点**（`setupSilentElevation`
只有声明没有调用），留着只会让人以为有这条能力；而且它真被调用过是会出事的 —— 面板的任务名叫
`ArknightsGarrisonElevated`，抄过来那版曾让「以管理员重启」拉起**面板的 exe**（2026-11-29 踩过）。

自检面板不再有提权行：能看见面板的进程一定是提权的，一栏永远写「已提权」是噪音（ADR-0063）。
引擎那边（`memrounds`）仍保留 `elevated` 读数与「未提权」这一档 —— 只为「读数与进程状态对不上」
时能说清原因，文案里不再指路任何设置项。

## 5. 卸载器补上删防火墙规则

- `netsniff.rs::ensure_firewall_rule()` 每次启动按**当前 exe 全路径**重建规则 `StrongholdHUD-NetTap`；
  之前没有任何地方删它 —— 卸载之后系统防火墙里会留一条指向已删文件路径的放行规则；
- 安装模式 `currentUser` → **`perMachine`**：`netsh advfirewall` 要管理员，用户级卸载器删不掉这条规则。
  perMachine 的安装 / 卸载都提权，钩子才做得成（本 app 反正每次启动都要管理员，这一步不算新增门槛）；
- `src-tauri/installer-hooks.nsh` 的 `NSIS_HOOK_POSTUNINSTALL` 跑
  `netsh advfirewall firewall delete rule name="StrongholdHUD-NetTap"`，用 `ExecToLog`：
  失败只留日志，不中断卸载（规则可能本来就不存在）。

## 6. 后果与边界

- **双击就要过一次 UAC**，包括「已经有实例在跑、只想把界面叫回来」那一次 —— 拒绝 UAC 就什么都不会发生，
  旧实例也收不到唤醒请求。这是这次改动最明显的体验代价，换来的是「能跑起来就一定能读数据」；
- 计划任务那条支路（`ADR-0010 §4` 的三段顺序）不再存在；`instance.<mode>.json` 的单实例判定不变，
  debug / release 仍是各自一份实例；
- 静默提权的安装入口从未上过界面，所以没有「老用户装着任务」要迁移的问题；
- 卸载仍**不删** `%APPDATA%\com.arknights.strongholdhud\`（对局记录 / 配置属于用户数据，删了不可恢复）；
- 未签名 exe + 启动即 UAC 会更容易被 SmartScreen / 杀软标记。这条**不是只能靠代码签名解决**：
  现在改为发布页公开 `SHA256SUMS.txt` + 如实声明未签名，见 ADR-0196。

## 7. 验收

- `pnpm type`；`pnpm verify`（钉住：清单是 `requireAdministrator`、`build.rs` 真的读了它、
  `main.rs` 的闸在 `boot_plan()` 之前、`win.rs` 里 `schtasks|TASK_NAME|ShellExecuteW|relaunch_elevated`
  一个都不剩、`api.ts` 没有 `restartAsAdmin` / `setupSilentElevation`、钩子删规则的名字与
  `FW_RULE` 一致、`installMode === "perMachine"`）；
- 实机（2026-12-12）：`Start-Process` 起 debug / release 两个构建都先弹 UAC，允许后 `app.log`
  出现 `--- HUD started pid=…`，热键那行 `注册=true`，`pnpm smoke` 23 项全过（含
  「self_check 不再报提权状态」）；把 exe 的 RT_MANIFEST 资源抠出来看，必须是合法 UTF-8 的 XML ——
  清单里混进非 ASCII 时，同一条命令会拦在「并行配置不正确」，连 UAC 都不弹；
- 卸载后 `netsh advfirewall firewall show rule name=StrongholdHUD-NetTap` 报「没有与指定条件匹配的规则」。
- 2026-12-12 整轮安装 → 卸载实测（`perMachine` 静默安装，`/S`）：安装到
  `C:\Program Files\StrongholdProtocolHud`（exe 71 MB / `uninstall.exe` / 卸载注册项 /
  「所有用户」开始菜单快捷方式齐全），装完**不自带**防火墙规则；从安装目录启动后 `app.log`
  出现 `--- HUD started`、两条热键 `注册=true`；按 app 那条 `netsh add` 形式建出规则
  （`enabled=True direction=Inbound action=Allow program=C:\Program Files\…\stronghold-hud.exe`）
  再静默卸载 —— **规则、安装目录、卸载注册项、开始菜单快捷方式四项全部清掉**，
  `Get-NetFirewallRule -DisplayName StrongholdHUD-NetTap` 返回空。
- 判规则在不在用 `Get-NetFirewallRule`（或 `netsh … show rule name=all` 里搜规则名），
  不要按 `netsh` 文本里的 `Rule Name:` 去数：那串随系统语言变（中文环境输出「规则名称:」），
  按英文标签数会得到恒 0 的假阴性。
