fn main() {
    // 前端产物（`../dist`）会被 `generate_context!` 内嵌进二进制：dist 变了必须重编，
    // 否则改了界面、release exe 还是旧的（tauri_build 默认只监听 tauri.conf.json /
    // capabilities，不监听 dist —— 2026-12-02 改盟约层数配色时踩过：`cargo build --release`
    // 0.35s 就“成功”，exe 时间戳没变）。
    println!("cargo:rerun-if-changed=../dist");
    println!("cargo:rerun-if-changed=app-manifest.xml");

    // **应用清单必须显式接上**（ADR-0182）：`tauri_build::build()` 用的是 tauri-build 自带的
    // 那份 `windows-app-manifest.xml`（只有 Common-Controls 依赖、没有 requestedExecutionLevel，
    // 等价于 asInvoker）。仓里的 `app-manifest.xml` 之前一直没人读 —— 结果就是「清单写的是
    // asInvoker 也好、requireAdministrator 也好，都跟 exe 无关」。这里换成自己的那份。
    //
    // ⚠️ 清单文件必须**纯 ASCII**，也不能带 `<?xml ?>` 声明：
    //  · `tauri-winres` 把清单编成 RC 字符串资源（每行一个 `" … "`），非 ASCII 会被转成系统
    //    ANSI 代码页（本机 936）的字节 —— 而 Windows 按 UTF-8 解 RT_MANIFEST，于是直接报
    //    「应用程序的并行配置不正确」，连 UAC 都弹不出来（2026-12-12 踩过）；
    //  · 同一个 writer 会在每行前后各加一个空格，所以 `<?xml` 不会落在文档最前面 —— 声明反而非法。
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app-manifest.xml"));
    let attributes = tauri_build::Attributes::new().windows_attributes(windows);
    tauri_build::try_build(attributes).expect("tauri-build 失败");

    // ── 构建指纹（ADR-0202）：exe 自己报「我是哪个 commit 编的」──
    //
    // 顺序：显式 `SPH_BUILD_COMMIT` → CI 的 `GITHUB_SHA` → 本机 `git rev-parse` → `local`。
    // **读不到 git 不能 panic**：干净检出（没有 .git 的源码包）、别人机器上解压的目录都要能编，
    // 退回 `local` 就行 —— 自检面板会照实写 `构建 local`，不假装有出处。
    let commit = std::env::var("SPH_BUILD_COMMIT")
        .ok()
        .or_else(|| std::env::var("GITHUB_SHA").ok())
        .and_then(|s| short_commit(&s))
        .or_else(git_short)
        .unwrap_or_else(|| "local".to_string());
    let time = std::env::var("SPH_BUILD_TIME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(utc_date);
    println!("cargo:rustc-env=SPH_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=SPH_BUILD_TIME={time}");
    println!("cargo:rerun-if-env-changed=SPH_BUILD_COMMIT");
    println!("cargo:rerun-if-env-changed=SPH_BUILD_TIME");
}

/// 统一的显示口径：小写、取前 7 位（`github.sha` 是 40 位，本机 `--short=7` 也是 7 位）。
fn short_commit(raw: &str) -> Option<String> {
    let s: String = raw.trim().chars().take(7).collect();
    s.chars().all(|c| c.is_ascii_hexdigit()).then(|| s.to_ascii_lowercase())
}

fn git_short() -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    short_commit(&String::from_utf8(out.stdout).ok()?)
}

/// 构建日期（UTC，`yyyy-MM-dd`）。不引 chrono：一次构建只要一个日期，按 civil-from-days 算就够。
fn utc_date() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 };
    format!("{y:04}-{m:02}-{d:02}")
}

