# ADR-0069：数据包 manifest 带上游戏版本（Client / Data）

> **决定**：`export_hud_data.ps1` 从 `arknights_actool/public/data/_provenance.json` 把
> `upstream.clientVersion` / `upstream.dataVersion` 抄进 HUD 数据包的 `manifest.json`
> （`sourceClientVersion` / `sourceDataVersion`），自检面板的「数据包」一行显示
> `<Client> · <sourceCommit> · <generatedAt>`。

## 背景

HUD 的静态数据包是 `arknights_actool` 在**某一次游戏版本**上抽出来的，但 manifest 原来只有
`sourceCommit`（代码仓提交）与 `generatedAt`（导出时间）。2026-12-02 游戏从 2.7.91 跳到 2.8.01、
卫戍协议从 V3_1 扩到 V3_1_1，代码仓提交和游戏版本不再一一对应：只看 `sourceCommit` 分不清
「这份包是 2.7.91 的还是 2.8.01 的」，排查「首领血量 / 路线为什么还是旧的」只能去翻
`public/data/_provenance.json`。

`_provenance.json` 已经由数据管线写好了这两个字段，导出时顺手带过来成本最低。

## 决定

1. `scripts/export_hud_data.ps1` 在写 manifest 时读 `public/data/_provenance.json`，
   新增两个字段：
   - `sourceClientVersion`：`upstream.clientVersion`（如 `2.8.01`）
   - `sourceDataVersion`：`upstream.dataVersion`（如 `26-11-27-15-06-12-14016618`）
2. `HudSelfCheck.vue` 的「数据包」一行从 `sourceCommit · generatedAt` 改成
   `sourceClientVersion · sourceCommit · generatedAt`；旧包没有这个字段时显示 `?`。
3. 这是**纯增量**：`files` 哈希表、`counts`、`kind` 都不动，`pnpm data:check` 的校验逻辑不变。

## 边界

- manifest 仍然不是「数据内容」的一部分，不进 `files` 哈希表。
- 游戏版本以数据管线为准；HUD 不自己解析客户端版本，也不在运行时猜。
- 客户端美术（立绘 / 半身像 / 敌人 Spine）有独立的 `assets/art/_manifest.json` 台账，
  不在这个字段的覆盖范围内。
