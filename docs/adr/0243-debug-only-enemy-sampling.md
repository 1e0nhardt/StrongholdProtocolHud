# ADR-0243：敌人数值采样只在 debug 构建启用

> **决定**：`enemy_stats_start` 只在启用 Cargo `debug_assertions` 的 debug 构建自动启动；release 构建不建采样线程、不读敌人属性、不写 `enemy-stats/*.jsonl`。debug 构建的采样口径、字段与对表脚本不变。

## 1. 为什么

2026-12-23 两轮实机样本已经完成 12-23 倍率表的验证；采样是开发期的诊断能力，不需要在发行版里常驻。
第二局日志记录了约 423 拍：420 拍走 Scheduler 指针链，常规单拍不足 1 ms；但遇到链路失败 /
收尾回退扫堆时，出现过 **1.35 s、4.56 s、7.44 s** 的单拍尖峰。这些尖峰发生在独立线程里，
不阻塞 HUD 主轮询，但对普通用户没有收益，不应让发行版承担这份开销。

此前 ADR-0058 / ADR-0101 记录的「发行版也自动采、自动写盘」由本 ADR 取代；采样口径本身仍按
ADR-0058、ADR-0241 与 ADR-0242。

## 2. 改动

- `src-tauri/src/lib.rs` 的 setup 调用加 `#[cfg(debug_assertions)]`；release 不创建采样线程；
- `enemy_stats_start` / `enemy_stats_stop` 两个 Tauri 命令仍保留原签名，release 下不做任何采样动作，
  只返回当前快照；`memrounds::enemy_stats_start` 自身也加 release 早退，防止其他调用路径绕过；
- `enemy_stats_stop` 同样在 release 早退；
- 已经落盘的 `enemy-stats/*.jsonl` 不删除；发行版只是不再新增 / 更新它。

## 3. 边界与验证

- 只认 Cargo 的构建档位，不新增运行时设置或环境变量；`pnpm app` / `tauri dev` 的 debug 构建照常采，
  `pnpm tauri build` 的 release 构建不采；
- `enemy-stats` 的字段、去重与对表脚本不受影响，后续要采新版本数据仍用 debug 构建打一局即可；
- 验证：`scripts/verify_hud.mjs` 钉住 setup 的 cfg 门与 release 早退；`cargo test --lib`、
  `cargo check --release`、`pnpm type`、`pnpm verify`、`pnpm docs:check`。
