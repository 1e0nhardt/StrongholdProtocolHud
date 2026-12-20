# ADR-0234：对局记录用紧凑 JSON + gzip 存档

> **决定**：新写的对局记录改成 `match-*.json.gz`：先 `serde_json::to_vec` 紧凑序列化，再 gzip（flate2）。
读取统一走 `matchfile::read_match_value`，按 gzip 魔数自动兼容旧的未压缩 `match-*.json`。JSON 的字段名 / 结构 / 口径一律不变，前端仍收到同一份 JSON 对象。

## 1. 为什么

用户 2026-12-20：对局记录的 JSON 文件偏大。实测 41 份共 **20.72 MB**，平均 517 KB，
最新一份 631,889 字节；写入用 `to_string_pretty`，有 2.7 万个换行和大量缩进空白。

只做紧凑化就能去掉一半左右；对紧凑 JSON 再 gzip 可降到 3.4%。同一份记录：

| 形态 | 字节 | 相对原文件 |
|---|---:|---:|
| 原 pretty JSON | 631,889 | 100% |
| 紧凑 JSON | 268,008 | 42.4% |
| 紧凑 JSON + gzip | 21,674 | 3.4% |

全部 41 份：原 21.72 MB → 紧凑 9.14 MB → gzip 0.741 MB（含 saved-seeds 的记录目录共 0.747 MB）。
字段一个都不丢，
比改数据结构（差分 / 列式）风险小得多，压缩率也更高。

## 2. 口径

- **写入**：`write_match_plan` 用 `serde_json::to_vec` → gzip best 写盘；`SavePlan.file_name`
  的扩展名是 `.json.gz`。`saved-seeds.tsv` 记的是新的完整路径。
- **读取兼容**：`matchfile::decode_json_bytes` 看前两字节 `1f 8b`：是 gzip 就解压，否则当旧明文 JSON。
  解压后上限 64 MB（与原来的读入上限同口径）。旧 `.json` 继续可读，不要求一次全部迁移。
  所有读 `matches` 的业务入口都走同一读法：`history_list` 摘要、`history_get`、OBS 的历史金币样本。
- **文件名白名单**：`history.rs::is_match_file` 同时接受 `match-*.json` 与 `match-*.json.gz`；
  仍然是单段文件名、不许 `..`、只允许白名单字符。删除 / 在资源管理器定位都用返回的 `file` 原名。
- **一次性迁移**：启动时 `history::compact_legacy_matches` 把旧 `match-*.json` 转成 `.json.gz`；
  旧档的缩进用 `strip_json_whitespace` 按字节去掉（字符串外），不经过 `Value` 重序列化 ——
  避免把按 f32 写的 `102.99943542480469` 这类数以相邻的 f64 十进制重写。
  只迁能解析、写出的 gzip 回读后与旧文件 **JSON 语义相等** 的；先写新档、回读验证、改
  `saved-seeds.tsv` 里的路径，最后才删旧文件。失败的原样保留，未迁移的旧档照常被读取。
- **结算后补写 titles**：`patch_saved_titles` 对 gzip 档先解压、按原逻辑只替换
  `records.titles` 的方括号文本、再压回去；旧明文档路径不变。补写仍保持「除 titles 外字节不动」。
- 摘要里的 `file` / `size` 是实际文件（压缩后）的值；`mtime` 仍是文件修改时间。
- 旧存档 / 导入文件不需要手工解压：读路径按魔数判断。

## 3. 验证

- `cargo test --lib`：`matchfile` gzip / 明文往返、坏 gzip 报错、压空白时字符串与数字词法不动；
  `history` 的 `.json.gz` 扫描 / 读取 / 删除、旧 `.json` 迁移后 JSON 相等且索引改到新路径、重复迁移 no-op；
  `settlement` 新文件名以 `.json.gz` 结尾；`patch_saved_titles` 对明文与 gzip 都能补 titles。
- 2026-12-20 本机 41 份实档迁移前备份到临时目录后，启动时自动迁移；迁移后逐份 JSON 比对一致。
- `pnpm verify` / `type` / `build` / `smoke` 与文档索引照常通过。
