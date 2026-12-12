/**
 * 敌人头像的候选链（`public/enemy/<id>.png`）。
 *
 * 为什么单独一个文件：HUD 的 `EnemyAvatar` 只要这条口径，却曾经通过 `isStageModel`
 * 把整个集成战略关卡模型（约 167 KB）拖进前端闭包。口径本身与「关卡」无关，搬到这里
 * 之后两边都能用，且谁也不用再 import 大模型。
 *
 * 图标是**游戏显示单位**的美术（客户端 `spritepack/icon_enemies_*.ab`，`scripts/fetch_art_assets.ps1`
 * 的 `enemy` 分组），只按显示单位 id 出图。关卡文件里那些**逐关变体**自己没有图：
 * ro6 的 387 个敌人池 id 里 **32 个**查不到 `<id>.png`，其中 15 个是 `enemy_2133_shdopl*`
 * （伪装成不同单位的空值体 —— 2026-10-18 用户报「部分空值体的图片缺失」），另外 17 个是
 * 「中点 / 终点 / 净浊之焰」这类 `_2_b` / `_2` 变体。
 *
 * 这些变体在游戏里用的就是**基座单位的那张图**，所以这里给一串候选 id（先剥尾部数字、再按 `_`
 * 逐段剥，与抽取脚本 `rank_of` 的口径一致），前端 `@error` 时往后走一格：
 * `enemy_2133_shdopl_lancer` → `enemy_2133_shdopl` → 停（再剥下去是 `enemy_2133`，不是单位 id）。
 */
export function enemyIconIds(id: string): string[] {
  // `\w` 会把结尾的下划线也算进去（`enemy_2133_shdopl_` 不是单位 id），所以字符类里排除 `_`。
  const isUnitId = (x: string) => /^enemy_\d+_[A-Za-z0-9]/.test(x);
  const out: string[] = id ? [id] : [];
  let cur = id;
  for (let i = 0; i < 3; i += 1) {
    // 先剥「贴着名字的数字」（`enemy_2133_shdopl1` / `..._2`），剥完末尾可能留下下划线；
    // 没有数字可剥就按 `_` 去掉最后一段（`..._shdopl_lancer` → `..._shdopl`）。
    const digits = cur.replace(/\d+$/, "").replace(/_+$/, "");
    const next = digits !== cur ? digits : cur.slice(0, Math.max(cur.lastIndexOf("_"), 0));
    if (!next || next === cur || !isUnitId(next)) break;
    if (!out.includes(next)) out.push(next);
    cur = next;
  }
  return out;
}
