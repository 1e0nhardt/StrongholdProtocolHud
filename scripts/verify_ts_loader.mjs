/**
 * verify_hud 的 TS 解析器：让纯内核（liveRounds / hudStatus 等）能直接被 Node import。
 *
 * Node 能 strip TypeScript 类型，但不会：
 *   ① 展开 tsconfig / Vite 的 `@kit/*` 别名；
 *   ② 给 `./hudModel` 这种无扩展名的相对导入补 `.ts`。
 * 生产源码的 import 形状不为了测试改；这里只做同一套解析的验证侧 adapter。
 *
 * 只处理 `@kit/*` 与相对文件路径；node: / npm 包 / Vue 编译器等交给下一个 resolver。
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

/** 依次尝试原路径、`.ts`、`.tsx`、`/index.ts`；存在就返回 file URL。 */
function resolveFile(base) {
  for (const ext of ["", ".ts", ".tsx", "/index.ts"]) {
    const p = base + ext;
    if (fs.existsSync(p) && fs.statSync(p).isFile()) return pathToFileURL(p).href;
  }
  return null;
}

export async function resolve(specifier, context, nextResolve) {
  if (specifier.startsWith("@kit/")) {
    const url = resolveFile(
      path.join(ROOT, "packages", "sph-kit", "src", specifier.slice("@kit/".length)),
    );
    if (url) return { url, shortCircuit: true };
  }
  if (
    (specifier.startsWith("./") || specifier.startsWith("../")) &&
    context.parentURL?.startsWith("file:")
  ) {
    const url = resolveFile(
      path.resolve(path.dirname(fileURLToPath(context.parentURL)), specifier),
    );
    if (url) return { url, shortCircuit: true };
  }
  return nextResolve(specifier, context);
}
