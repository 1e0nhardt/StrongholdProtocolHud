# ADR-0228：OBS 直播页接中控台控制通道（只动六张卡的折叠视图）

> **决定**：OBS 浏览器源页面在 URL 带 `lcHub` / `lcClient` / `lcToken` 三段参数时，用 WebSocket
> 连到本机独立的「直播中控台」控制通道（`/ws/control`），登记六张实况卡片的折叠状态并接收
> `set` / `toggle`；页面只改已有的 `liveShut` 视图状态并回 `ack`。**不带参数时不连接，行为与原来
> 完全一样**。HUD 的只读 HTTP 服务、配置、数据与卡片口径都不变；桌面窗口不接这套。

## 1. 为什么

- 直播中控台（独立软件）要把观众弹幕变成画面动作，例如「查看 盟约」展开 HUD 的盟约卡、
  「收起 盟约」折回去。OBS 的浏览器源没有能从外部执行页面 JS 的接口，需要页面自己留一个
  控制入口。
- 页面里本来就有六张实况卡片的折叠状态（`liveShut` + `shut()`，ADR-0097 / ADR-0143），
  直接复用最稳：不用改卡片渲染，不碰数据口径，也不会动配置里的「默认折叠」。
- 让页面**主动外连**中控台，HUD 的本地服务就仍然是只读的（ADR-0226 的边界不破），
  不需要给 `127.0.0.1:17310` 加写接口，也不需要中控台反向代理或注入页面。

## 2. 接口

URL 参数（由中控台在生成浏览器源地址时追加）：

- `lcHub`：中控台控制通道地址，`ws://127.0.0.1:<port>/ws/control`；只接受回环地址
  （`127.0.0.1` / `localhost` / `::1`）的 `ws:` / `wss:`，其它地址视为无效、不启用。
- `lcClient`：这个页面的逻辑标识（HUD 直播源为 `hud-live`）。
- `lcToken`：中控台访问令牌。

三段参数缺任意一段，或 `lcHub` 不是本机回环地址：不连接、不报错，页面照旧。

连接后：

1. 以 `lcHub?token=<lcToken>&client=<lcClient>` 连 WebSocket，第一条消息发 `register`：
   `role = "page"`、`label = "HUD 直播"`，`capabilities` 列出六张实况卡片
   （`boss` / `bonds` / `rounds` / `mobs` / `output` / `bounty`），每项带
   `label`、`ops = ["set", "toggle"]`、当前 `state`（`open` / `closed`）。
2. 收到 `{"type":"command","id":…,"target":…,"op":"set","value":"open"|"closed"}`：
   只接受上述六个 target；`set` 设成对应状态，`toggle` 在当前状态上取反。改完后回
   `{"type":"ack","id":…,"target":…,"ok":true,"state":"open"|"closed"}`；target 不认识
   或 op/value 不合法时回 `ok:false` 与 `error`。
3. 连接断开后按退避重连，每次重连都重新登记当前状态。**期望状态由中控台保存**：本页刷新
   或 OBS 重载后，中控台会把上次成功的状态补发过来。

协议版本为 1，消息均为 JSON。

## 3. 实现与边界

- 新增 `src/obs/liveControl.ts`：只读 URL 参数、连 WebSocket、处理 `command` / 回 `ack`、
  断线重连。页面状态读写通过参数传入的接口，不直接碰 HudApp 内部。
- `src/obs/ObsApp.vue`：挂载后启动控制通道，卸载时断开；`HudApp` 加一个 `ref`。
- `src/components/HudApp.vue`：用 `defineExpose` 暴露 `lcGetLiveFolds` / `lcSetLiveFold`，
  键集合来自 `LIVE_CARDS`（`hudSections.ts`），内部只读写 `liveShut`。初值仍按 `shut()` 的
  原口径：直播快照里 `liveCards` 为空，所以默认全展开。
- 不新增 HTTP 写接口；不改 `obs.rs` 的只读服务；不写配置、不落盘；无对局时看板照旧隐藏。
- 桌面端（Tauri 窗口）不走这套逻辑，也不会因为多了这个适配器而改变。
- 弹幕指令 → 规则 → 控制命令的映射在独立的直播中控台里；HUD 只负责「登记状态 + 接受
  这六个折叠开关的设定」。弹幕不能借此控制 HUD 的其它东西。

## 4. 怎么验证

- `pnpm type`、`pnpm verify`、`pnpm build` 通过。
- 中控台侧已有模拟页面验证：登记、`command` / `ack`、断开后按期望状态补发。
- OBS 里给 HUD 浏览器源地址追加三个参数后，在中控台手动切换六张卡片的展开 / 折叠，并在
  刷新浏览器源后确认状态由中控台补回；不带参数时页面表现不变。
