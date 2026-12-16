# 第三方素材与依赖声明

> 这份文件管两件事：**游戏素材与数据的归属**，以及**随包分发的开源依赖的许可**。
> 本仓**代码与文档**的许可见 [LICENSE](./LICENSE)（MIT）—— 它**不覆盖** `public/` 里的游戏素材与数据。

## 1. 许可范围

| 对象 | 许可 | 说明 |
|---|---|---|
| 本仓代码（`src/` `src-tauri/src/` `packages/` `scripts/`） | **MIT**（见 [LICENSE](./LICENSE)） | 可自由使用、修改、再分发、商用（但见 §2：素材不在授权范围内） |
| 本仓文档（`docs/` `README.md`） | **MIT** | 同上 |
| `docs/images/readme/` 的界面截图 | **不授权**（见 §2） | 截图里含游戏素材与界面，仅作功能展示 |
| `public/` 里的游戏素材与数据表 | **不授权**（见 §2） | 权利属于鹰角，本仓只是在本机使用；`public/` 不入库 |
| 发行包里的第三方依赖 | 各自许可（见 §3） | 发行包（exe / 安装器）是「代码 + 素材 + 依赖」的组合，三部分分别适用各自条款 |

> 本仓没有对 `public/` 里的内容主张任何权利；如果你把发行包再分发出去，**素材那一部分的风险由分发者承担**。

## 2. 游戏素材与数据

- 《明日方舟》（Arknights）及其客户端资源、游戏数据表的著作权归**上海鹰角网络科技有限公司**
  （Hypergryph / Studio Montagne）所有；
- 本仓 `public/` 里的内容（`data/` 的静态表、`avatar/` 头像、`enemy/` 敌人图、`skill/` 技能图标、
  `stage-act3/` 战场图、`ui/` 客户端图标）由**本机客户端解包**得到，用于让本工具在本机显示
  「这一局」的信息；
- 这些内容**不随 MIT 授权**，本仓也不以任何方式主张其权利；`public/` 不入 git（不随源码分发）；
- 发行包里打包它们只是**运行所需**（HUD 离线可用），不代表获得了再分发授权；
- 不提供游戏本体、不提供破解、不绕过付费；如权利人认为本项目不当使用了其内容，
  请提出，会移除相应文件与发行包。

## 3. 开源依赖

### 随发行包分发的（运行时）

| 依赖 | 许可 |
|---|---|
| `tauri` / `wry` / `tao`（窗口与 WebView2 壳） | MIT / Apache-2.0 |
| `windows-sys`（Win32 API 绑定） | MIT / Apache-2.0 |
| `serde` / `serde_json`（配置与数据序列化） | MIT / Apache-2.0 |
| `image`（PNG 解码，截图与头像） | MIT / Apache-2.0 |
| `brotli` / `brotli-decompressor`（内嵌资源的压缩） | BSD-3-Clause AND MIT |
| `cssparser` / `selectors` / `dtoa-short` / `option-ext` | **MPL-2.0** |
| `vue`（前端框架） | MIT |
| `@tauri-apps/api`（前端 IPC 绑定） | MIT / Apache-2.0 |

**MPL-2.0 说明**：这四个 crate 是文件级 copyleft。本项目**没有修改**它们的源码，按 MPL-2.0 §3.2
以未修改的形式使用；如果将来修改，需要按 MPL-2.0 公开被修改文件的源码。

其余依赖都是 MIT / Apache-2.0 / BSD / Zlib / ISC / Unicode-3.0 这类宽松许可，或是
「MIT 或 Apache-2.0 二选一」的双许可（本项目一律取 MIT 那一支）。完整清单：
[`src-tauri/Cargo.lock`](src-tauri/Cargo.lock)（2026-12-12 共 417 个 crate）。

### 只在构建期用、不随包分发的

`vite`（MIT）、`typescript`（Apache-2.0）、`vue-tsc`（MIT）、`@vitejs/plugin-vue`（MIT）、
`@tauri-apps/cli`（MIT / Apache-2.0）、`pnpm`（MIT）。它们的产物只影响构建，不进入发行包。

### 程序图标

[`src-tauri/icons/icon.svg`](src-tauri/icons/icon.svg) 里的棋子（车）与底部 `STRONGHOLD HUD` 铭文是字形轮廓：
棋子取自 **Noto Sans Symbols 2**（SIL OFL 1.1，© 2022 The Noto Project Authors），
铭文取自 **JetBrains Mono**（SIL OFL 1.1，© 2020 The JetBrains Mono Project Authors）。
随包只含这两段字形路径，不随附字体文件；图标的其余部分为原创。

### 素材工具

解包与数据管线用到 [Ark-Unpacker](https://github.com/isHarryh/Ark-Unpacker)（MIT）与
UnityPy（MIT），都在上游仓 `arknights_actool` 里使用，不随本仓发行包分发。

## 4. 非官方声明与风险披露

- **本工具是非官方作品**，与上海鹰角网络科技有限公司无任何关联；「明日方舟」「Arknights」
  「卫戍协议」等名称与标识是鹰角的商标，本项目只做描述性使用；
- 数据来源是**本机已安装的客户端**（TCP 旁路 + 只读进程内存）：**不写内存、不注入、不挂钩子、
  不修改游戏文件、不联网上报**；
- 它仍然会读取游戏进程、监听本机回环网卡，并需要管理员权限（`requireAdministrator`）与一条
  防火墙入站放行规则。**这可能与游戏的用户协议相冲突，使用风险自担**；
- 不承诺任何可用性：游戏更新会让内存偏移失效（届时由版本闸停止内存读取，见
  `docs/adr/0183`），导致看板只剩抓包那一半；
- 本项目不收集任何遥测；所有数据（`config.json` / `app.log` / `matches\` / `diagnostics\`）
  都只写在 `%APPDATA%\com.arknights.strongholdhud\`。
