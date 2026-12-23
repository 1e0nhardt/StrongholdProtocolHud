/**
 * 生成 `SHA256SUMS.txt`：发行件的 sha256，给**不做代码签名**时的替代核验手段（ADR-0196）。
 *
 * 产物（两行，格式与 `sha256sum -c` 兼容，不带注释）：
 * ```
 * <hash>  StrongholdProtocolHud_0.2.4_x64-setup.exe
 * <hash>  stronghold-hud.exe
 * ```
 * 发版时把它和这两个文件一起挂到发布页：用户下完算一遍哈希就能确认「拿到的是不是发出去的那份」。
 *
 * 用法：`pnpm checksums`（先 `pnpm tauri build`）。缺发行件时直接失败（不生成半份清单）。
 */
import { createHash } from "node:crypto";
import fs from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = join(ROOT, "SHA256SUMS.txt");

const portable = join(ROOT, "src-tauri", "target", "release", "stronghold-hud.exe");
const nsisDir = join(ROOT, "src-tauri", "target", "release", "bundle", "nsis");

if (!fs.existsSync(portable) || !fs.existsSync(nsisDir)) {
  console.error("找不到发行件：先 pnpm tauri build（cargo build --release 出的是空壳，不算）");
  process.exit(1);
}
// 安装器按 mtime 取最新一份：目录里留多份旧版本时不至于算错
const setups = fs
  .readdirSync(nsisDir)
  .filter((n) => n.toLowerCase().endsWith("-setup.exe"))
  .map((n) => ({ name: n, path: join(nsisDir, n), mtime: fs.statSync(join(nsisDir, n)).mtimeMs }))
  .sort((a, b) => b.mtime - a.mtime);
if (!setups.length) {
  console.error(`找不到安装器：${nsisDir}（先 pnpm tauri build）`);
  process.exit(1);
}

/** 逐块算，别把 70 MB 一次读进内存 */
function sha256(path) {
  const h = createHash("sha256");
  const fd = fs.openSync(path, "r");
  const buf = Buffer.alloc(1 << 20);
  try {
    for (;;) {
      const n = fs.readSync(fd, buf, 0, buf.length, null);
      if (!n) break;
      h.update(buf.subarray(0, n));
    }
  } finally {
    fs.closeSync(fd);
  }
  return h.digest("hex");
}

const files = [setups[0], { name: "stronghold-hud.exe", path: portable }];
const lines = [];
for (const f of files) {
  const hash = sha256(f.path);
  const mb = (fs.statSync(f.path).size / 1024 / 1024).toFixed(2);
  lines.push(`${hash}  ${f.name}`);
  console.log(`  ${hash.slice(0, 16)}…  ${f.name}  ${mb} MB`);
}
fs.writeFileSync(OUT, lines.join("\n") + "\n", "utf8");
console.log(`\n已写 ${OUT}`);
console.log("发版时把它和这两个文件一起挂到发布页（用户在本地算一遍就能核对）。");
