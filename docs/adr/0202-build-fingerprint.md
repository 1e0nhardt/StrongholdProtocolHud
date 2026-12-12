# ADR-0202：构建指纹 —— exe 自报「我是哪个 commit 编的」

> **决定**：`src-tauri/build.rs` 把构建 commit 与构建日期编进二进制（`SPH_BUILD_COMMIT` / `SPH_BUILD_TIME`
> → `env!`），`self_check` 多回一格 `build: { commit, time }`，「ⓘ 自检」面板底部写一行
> `构建 <sha7> · <yyyy-MM-dd>`。取值顺序：`SPH_BUILD_COMMIT` → CI 的 `GITHUB_SHA` → 本机
> `git rev-parse --short=7 HEAD` → `local`（读不到 git 不报错）。

## 1. 为什么

来源证明（ADR-0201）能回答「这个 exe 是不是那次 CI 构建」，但它要 `gh` + 网络 + 仓库名；
发布页被替换时，`SHA256SUMS.txt` 会跟着被替换。**二进制自己说得出出身**是另一条独立的证据：

| 想核什么 | 改之前 | 改之后 |
|---|---|---|
| exe 是哪个 commit 编的 | 只能信发布页的说法 | 自检面板写 `构建 <sha7>`，对着 `git rev-list -n1 <tag>` 比 |
| 谁编的（本机还是 CI） | 看不出来 | CI 产物与 tag 的 commit 对得上；本机构建是本机 `HEAD` 或 `local` |
| 什么时候编的 | 只能看文件时间戳（可改） | 编译期写进二进制，不随文件系统变 |

## 2. 实现

- `build.rs`：按上表顺序取值、统一成 7 位小写十六进制；日期在编译期按 UTC 算（`civil-from-days`，
  不引 `chrono`）；`cargo:rerun-if-env-changed` 两个变量，改了环境变量会重编。
- `git_short()` 用 `Option` 串联、失败返回 `None` —— 干净检出（没有 `.git` 的源码包）、别人解压的目录
  都要能编，退回 `local` 即可。
- `lib.rs::self_check` 加 `"build": { "commit": env!("SPH_BUILD_COMMIT"), "time": env!("SPH_BUILD_TIME") }`。
- `src/api.ts`：`SelfCheck` 加可选字段 `build?: { commit: string; time: string }`（老快照 / 别的构建没这格时前端不该崩）。
- `HudSelfCheck.vue`：面板底部一行，比正文再淡一档。按 ADR-0063 只写事实，不写怎么核 —— 怎么核在玩家文档。

## 3. 代价与边界

- **不追求与 CI 产物一致**：日期是编译时刻，所以两次构建的 exe 必然不同；本方案不承诺逐字节可复现（ADR-0201 §6）。
- **`local` 是诚实的**：没有 git 就写 `local`，不编造假 sha；用户看到 `local` 就知道这份不是 tag 产物。
- **不是签名**：指纹可被伪造 —— 谁改了源码再编一次，指纹会跟着变成他自己的 commit。它解决的是
  「这份 exe 自称出自哪个 commit」，与「这个 commit 的内容是否善意」是两件事，后者靠公开源码与只读边界。
- **`SPH_BUILD_TIME` 可覆盖**：CI 想钉死日期时显式传；不传就用 runner 的 UTC 日期。

## 4. 验收

- `pnpm type` + `pnpm verify`（断言 `build.rs` 的两个 `rustc-env`、`local` 兜底、`self_check` 的 `build`、
  前端类型与面板渲染）；
- `pnpm smoke`（CDP 里读 `self_check`，`build.commit` 非空）；
- 装出来的发行件打开「ⓘ 自检」，底部 `构建 <sha7>` 等于该 tag 的 commit 前 7 位。
