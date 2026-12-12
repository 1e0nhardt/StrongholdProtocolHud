# ADR-0191：面向玩家的发布物料 —— 四篇文档 + 更新日志 + issue 模板

> **决定**：玩家侧物料放在 `docs/player/`（下载安装 / 首次运行与权限 / 常见问题 / 反馈）+
> 根目录 `CHANGELOG.md` + `.github/ISSUE_TEMPLATE/`；同时把**发行元数据**改成不与「非官方」
> 冲突的值（`bundle.publisher`、crate `authors`），并让自检的「前台」行真的用上
> `foregroundFullscreen`。

## 1. 为什么玩家文档放 `docs/player/`

放仓根的 `README` 会越写越长，放另一个仓又没人维护。放 `docs/` 下面换来两个免费约束：

- `pnpm docs:check` 要求**每篇都被索引登记**（`gen_docs_index.mjs` 加了 `player/` 分组），
  新建一篇忘了登记就红；
- 每篇开头必须有一句 `> **结论**`，写不出这一句通常说明这篇不知道该回答什么。

代价是这个目录继承开发文档的目录约定表 —— 已在那张表里补了一行说明。

## 2. 四篇文档各自回答什么

| 文档 | 回答 | 不写什么 |
|---|---|---|
| `01-下载与安装` | 两种形态、系统要求、装到哪、快捷方式、怎么卸、绿色版怎么清防火墙规则 | 不写内部实现 |
| `02-首次运行与权限` | 为什么每次都要 UAC、三块窗口、两个热键、托盘、数据目录、退出 | 不写 ADR 编号 |
| `03-常见问题` | 看不到 / 没数据 / 报错 / 杀软 / 隐私 —— 每一条都对着自检的那一行 | 不承诺「一定会修」 |
| `04-反馈与问题报告` | 提问题带什么（诊断包 / 客户端版本 / 截图）、哪些是预期行为 | 不收账号信息 |

`CHANGELOG.md` 用 Keep a Changelog 的口径、只有 `0.1.0` 一节：写「这一版特意做了什么」与
「已知问题」，不写开发过程。

**玩家文档不写 ADR 编号**：决策史是开发侧的事，玩家需要的是「现在是什么行为、为什么」。

## 3. 发行元数据：publisher 不能叫 `arknights`

装一次再卸掉（2026-12-12 实测）暴露了一个和「非官方」直接冲突的细节：

| 项 | 改之前 | 改之后 |
|---|---|---|
| 设置 → 应用里的发布者 | `arknights` | `StrongholdProtocolHud` |
| `src-tauri/Cargo.toml` 的 `authors` | `["you"]` | `["StrongholdProtocolHud authors"]` |

发布者写着 `arknights` 会让人以为这是鹰角官方的东西 —— 与 `NOTICE.md` 的「非官方」自相矛盾。
现在由 `bundle.publisher` 显式钉住。

同一轮实测还确认了这些（写进了玩家文档，避免照着猜）：

| 事实 | 值 |
|---|---|
| 安装目录 | `C:\Program Files\StrongholdProtocolHud\`（**perMachine**） |
| 主程序 / 卸载器 | `stronghold-hud.exe`（71.33 MB）/ `uninstall.exe` |
| 快捷方式 | 开始菜单 `StrongholdProtocolHud`（所有用户）**+ 桌面**（`C:\Users\Public\Desktop`） |
| 卸载项 | `StrongholdProtocolHud` 0.1.0，`InstallLocation` 指向上面那个目录 |
| 静默卸载 | 程序目录与快捷方式都清干净；`%APPDATA%` 保留 |

## 4. 自检「前台」行：独占全屏要说出来

`self_check` 早就返回 `foregroundFullscreen`，但前端**没有消费方**，而 README 却写着「自检会提示」。
现在「前台」一行在游戏铺满屏幕时写 `游戏（独占全屏）`，悬停说明「透明置顶窗贴不上独占全屏，
改用窗口化 / 无边框」—— 这正是常见问题里「看不到 HUD」的第 4 条。

## 5. 边界

- issue 模板里的 `OWNER/REPO` 是**占位**：建仓之后要一次性替换成真实地址（现在没有 remote）；
- 发布页要同时挂 `LICENSE` 与 `NOTICE.md`（ADR-0190 §5），玩家文档不重复它们的全文，只链过去；
- 文档里的路径 / 体积 / 卸载行为都来自 2026-12-12 的实机安装；改动安装形态要同步这四篇；
- 更新日志只记玩家可见的变化；内部重构不写。

## 6. 验收

- `pnpm verify` 钉住：四篇文档 + `CHANGELOG.md` 存在、README 有链接、issue 模板存在、
  `bundle.publisher` 不是 `arknights`、自检「前台」行用得上 `foregroundFullscreen`；
- `pnpm docs:index` 后索引里出现 `player` 分组，`docs:check` 通过；
- 静默安装 / 卸载各一次（2026-12-12）：发布者显示 `StrongholdProtocolHud`，目录与快捷方式
  卸载后无残留。
