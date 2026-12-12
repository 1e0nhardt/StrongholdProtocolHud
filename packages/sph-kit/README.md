# @arknights/sph-kit

卫戍协议 HUD 与桌面助手**共用的领域层**（纯内核 + 两个小组件），用源码 alias 直接被两边引用，
不单独构建、不发布。

## 为什么有它

HUD 与面板都要读同一批静态产物（`public/data/*.json`）、都要按同一套口径解释地图 / 盟约 / 敌人，
而 HUD 又要独立成自己的 app。把这份口径放在任何一个 app 里，另一个就得复制一份 ——
复制之后两边一定会分叉（`mapModel` 的路线与槽位逻辑还在演进）。

## 里面有什么

| 文件 | 职责 |
|---|---|
| `data.ts` | `public/data/*.json` 的加载器（fetch + 内存缓存，唯一入口） |
| `dataTypes.ts` | 上述产物的类型定义（含 `RichTextData`） |
| `mapModel.ts` / `gridPath.ts` | 卫戍协议棋盘、出怪槽位、路线、战力换算 |
| `bondModel.ts` | 盟约分组口径 |
| `enemyModel.ts` | 敌人图鉴（图鉴号 / 四维 / 能力） |
| `richText.ts` | 游戏富文本 → token（`RichText.vue` 的输入） |
| `homography.ts` | 战场截图 ↔ 网格的单应矩阵 |
| `utils.ts` | 小工具（`clamp`、名字比较等） |
| `enemyIcon.ts` | 敌人头像的候选链（`enemy_xxx_variant` → 基座 id） |
| `components/` | `EnemyAvatar.vue`（带候选链回落）、`RichText.vue` |

## 边界（别往这里塞）

- **不放** HUD 自己的东西：`hudModel` / `hudStatus` / `hudRecords` / `liveRounds` 归 `apps/hud`。
- **不放** 面板自己的东西：`isStageModel`（集成战略关卡）、`chessModel` / `operatorStats`（干员）。
- **不做副作用**：不碰 DOM、不 import `@tauri-apps/api`、不读写配置、不打印日志。
  这条纪律让 `verify_*.mjs` 能直接把内核 transpile 后 import 来断言。

## 怎么用

```ts
import { dataApi } from "@kit/data";
import { buildMapModel } from "@kit/mapModel";
import EnemyAvatar from "@kit/components/EnemyAvatar.vue";
```

alias 配在仓库根 `vite.config.ts`（`@kit` → `packages/sph-kit/src`）与 `tsconfig.json` 的 `paths`。
`apps/hud` 有自己的 vite 配置，用同样的 alias 指到这里。
