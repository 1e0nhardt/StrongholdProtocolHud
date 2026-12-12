# ADR-0144：设置页第二组「热键」可重绑 + 设置页脚写版本信息

> **决定**：设置浮窗第二组是**热键** —— 「显示 / 隐藏」与「截图」两条全局热键都能重绑（点一下键帽，
> 再按新组合，Esc 取消），落 `config.hotkeys`（`{ text, vk, ctrl, alt, shift, win }` × 2）；
> 写入口是 `hud_set_hotkeys`：落盘 → 叫醒热键线程重新登记 → 广播 `hotkey-state`。
> 设置页最下面加一行**版本信息**：应用版本 + 数据包版本（`manifest.json` 的客户版本与生成日期）。

## 1. 两条热键与绑定规则

| 项 | 作用 | 缺省 | 配置键 |
|---|---|---|---|
| 显示 / 隐藏 | `Ctrl+Alt+H`：信息窗显示 / 隐藏（ADR-0099） | `Ctrl+Alt+H` | `hotkeys.toggle` |
| 截图 | `Ctrl+Alt+S`：抓一张游戏客户区（ADR-0124） | `Ctrl+Alt+S` | `hotkeys.shot` |

- **至少要一个修饰键**（Ctrl / Alt / Shift / Win）：全局热键是系统级的，裸键会把游戏里的按键抢走；
- **两条不许撞同一个组合**：前端不接、Rust 侧第二条也会跳过（`apply_hotkeys` 里 `shot == toggle` 直接判失败）；
- 只收常见键：字母 / 数字 / `F1`–`F12` / 方向键 / Home·End·PgUp·PgDn·Insert·Delete / 常见符号键。
  不认识的键**不写进配置**（宁可不改，也不留一个按不出来的热键）；
- 录制时全局 `keydown` 被接管（capture 阶段、`preventDefault`），`Esc`= 取消，纯修饰键按下不算；
- 存的是 **`vk` + 四个修饰键**（Win32 `RegisterHotKey` 的 virtual-key / fsModifiers），`text` 只用于显示 ——
  所以前端不用把键名表塞给 Rust，Rust 也不用维护一张字符串解析表。

## 2. 改热键为什么要「线程消息」

`WM_HOTKEY` **只投给注册它的那个线程**（线程级热键的规矩），所以登记与消息循环必须在同一条线程上
（`hud.rs::spawn_hotkeys`）。改配置的命令跑在 IPC 线程上，碰不到那条线程的登记状态，于是：

```
hud_set_hotkeys（IPC 线程）
  ├ config.hotkeys 落盘（save_config 的 keep 保住它）
  ├ emit "hotkeys"                     → 两个窗口的 config 副本跟上
  └ HOTKEY_PENDING = 新的一对；PostThreadMessageW(tid, WM_APP+1)
        └ 热键线程：Unregister 旧的 → Register 新的 → 存两个 OK 标记
             ├ 任一失败：SetTimer 2 s 重试（WM_TIMER，只补**没登记上**的那条）
             └ emit "hotkey-state" { toggle, shot } → 设置页据此写「被占用」
```

- 重试**只补失败的那条**：同一个 id 重复 `RegisterHotKey` 必然失败，会把已经好的标记翻成 false；
- 热键线程 id 存在 `HOTKEY_TID`（`GetCurrentThreadId`），线程起来前是 0（这时命令只写 PENDING，
  线程启动时会读配置登记一遍，不会丢）；
- 自检面板的 `hotkey_toggle` 口径不变（`hotkey_ok()` 现在读同一组标记的第一位）。

## 3. 页脚版本信息

设置浮窗最后一行（`.set-foot`）两段只读数据：

```
版本 0.1.0     数据包 2.8.01 · 2026-12-08
```

- 应用版本来自 `self_check.appVersion`（Rust 的 `CARGO_PKG_VERSION`，与 exe 一致）；
- 数据包版本来自 `public/manifest.json` 的 `sourceClientVersion` + `generatedAt`（只取日期）；
  读不到就只写应用版本（不编造）。
- 不写「如何更新数据包」这类引导（ADR-0063）。

## 4. 验证

- `cargo check` / `cargo test`：`hud.rs` 的热键线程、`WM_HOTKEY_REREGISTER`、`rearm_hotkeys`、
  `hotkey_flags`、`retry_missing` 都在；配置两处 `keep` 列表带上 `hotkeys`；
- `scripts/verify_hud.mjs`：`config.hotkeys` 前后端同形、命令注册、两条热键的录制 / 冲突判断 /
  至少一个修饰键、`hotkey-state` 监听、页脚两段版本；
- 实机：点「显示 / 隐藏」键帽 → 按 `Ctrl+Shift+F9` → 立刻生效（按一下能开合信息窗）；
  改成一个被别的程序占着的组合 → 设置页那一行出现「被占用」，换回能用的组合就消失；
  两条按同一个组合 → 不接；页脚显示版本与数据包。

## 5. 不改什么

- `Ctrl+Alt+S` 截图链路的载荷与落盘（ADR-0124）不动；
- 托盘菜单、`hud` 开关、窗口拖动 / 尺寸不动；
- 自检面板的字段与文案不动（`hotkey_toggle` 仍是「显示 / 隐藏」那条的状态）。
