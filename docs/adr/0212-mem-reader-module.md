# ADR-0212：List / Dictionary 读取收进 `memread.rs`（字节源 seam）

> **决定**：把 `memrounds.rs` 里 11 个 List / Dictionary 读取器的**实现**收进新建的
> `src-tauri/src/memread.rs`：一个 `MemSource` trait（`read(addr, buf) -> Option<usize>` 与
> `string(va) -> Option<String>`）撑起两个 adapter —— `memrounds.rs` 的 `LiveMem(w::Handle)` 与
> 测试里的 `FakeMem`（稀疏字节内存）。`memrounds.rs` 保留原名、原签名的薄包装，调用点不动。

## 1. 依据

- 这 11 个读取器（`list_size` / `list_items` / `list_i32` / `list_f32_of` / `list_dict_pairs` /
  `list_dict_str_pairs` / `dict_int_entries` / `dict_int_entries_layout` / `dict_ref_entries` /
  `dict_pairs` / `dict_entries`）各自重复 List / Dictionary 的头解析与步长算术，上限与失败语义
  （跳过坏项 / 整张空 / 候选中止 / `NaN`）又各不相同；之前没有任何 Rust 单测碰过它们。
- 布局随客户端构建变化（ADR-0047 §4、ADR-0135、ADR-0183）；各读取器的失败语义
  与候选顺序是行为的一部分，不能顺手「统一」。
- `dict_int_entries_layout` 还有一个额外调用（`self_battle_status`）：先读、按类名过滤、没命中
  再换第二套布局；这个顺序也要保留，但布局参数不该暴露给调用方。
- 文件里其余内联的 List / Dictionary 头读取（探针、转储、扫描启发式里）**不在本次范围**；
  它们共享的规则与这 11 个读取器并不相同，留待以后。

## 2. Interface 与规则

- `MemSource`：`read` 与 `w::read` 同语义（可部分读，返回实际字节数；一个字节都读不到才 `None`）；
  `string` 读 il2cpp String（活适配器委托 `read_str`，测试用映射）。
- 模块内部私有的 `rd_i32` / `rd_u64` / `rd_f32`：要求整宽读到才返回值。
- 暴露的语义读取器：`list_size`、`list_items`、`list_i32`、`list_f32_of`、`list_dict_pairs`、
  `list_dict_str_pairs`、`dict_int_entries`、`dict_int_entries_validated`、`dict_ref_entries`、
  `dict_pairs`、`dict_entries`；**偏移、步长、上限与候选探测都藏在实现里**，不在文档展开。
- 逐读取器**严格等价**：本次只做搬家，不改各自的布局、上限、跳过 / 中止 / 回退顺序与失败返回值；
  具体布局常量以 `memread.rs` 为准，取证笔记在私有取证仓。

## 3. 迁移

- `memrounds.rs`：加 `LiveMem(w::Handle)` 实现 `MemSource`（`read` → `w::read`，`string` →
  `read_str`）。10 个语义读取器在**原位置**换成薄包装，名字 / 签名 / `#[cfg(target_os = "windows")]`
  不变；`dict_int_entries_layout` 从 `memrounds.rs` 删除；`self_battle_status` 改用
  `dict_int_entries_validated`。
- `positions_of_list`、`dict_raw`、探针、`mod w` 与所有内联读取保持不动。
- 共享的「按序试候选布局」引擎在 `memread.rs` 里：每个候选带自己的校验（`Row::Keep / Skip / Abort`），
  读取器保留各自的失败策略。

## 4. 验证

- `memread.rs` 内 `#[cfg(test)]` 的 `FakeMem`（稀疏字节内存 + `put_i32` / `put_u64` / `put_f32` /
  `put_bytes` / `put_string`）有 11 组测试：逐读取器覆盖合法路径、头非法、越界、上限边界、
  跳过与中止的差异、布局回退顺序、字符串键、`NaN`。
- `cargo test --lib --manifest-path src-tauri/Cargo.toml`：134 passed，2 ignored（新增的 11 个
  `memread::tests` 在内）；`pnpm verify` 313 项通过、`pnpm type` 通过。
- 测试 harness 带 `requireAdministrator` 清单；CI 的 windows-latest runner 本身是管理员。
  本机没有管理员终端时可用 `__COMPAT_LAYER=RunAsInvoker` 跑 `cargo test --lib`（这些单测不依赖
  提权）。

## 5. 后果

- List / Dictionary 的布局知识集中在一处，且第一次有测试穿过它们；新读取器只往 `memread.rs`
  加，不再在 `memrounds.rs` 里复制头解析。
- 调用点与 `verify_hud.mjs` 对这些函数签名的源码断言保持不变；行为与迁移前逐条等价。
- 内联在探针 / 转储里的 List 头读取仍是下一批候选（本次未动）。
