# ADR-0141：棋子图鉴的筛选 chips 并进筛选条（第二行），条目区从条下面才开始

> **决定**：棋子图鉴「等阶 / 核心 / 附加」展开的那组 chips 从**筛选条外面**挪进 `.ia-filters`
> **里面**，用 `flex: 1 1 100%` 占满第二行 —— 过滤 tag 与过滤列表是同一块面板（同一层底、同一条
> 下边框），图鉴条目从筛选条下面才开始；收起态仍然只有那 40px 一行。

## 1. 原来长什么样

ADR-0092 给棋子图鉴定的结构是「工具栏 + 筛选条 + 网格」。筛选条里放三枚胶囊（`等阶 · 全部`
/ `核心 · 全部` / `附加 · 全部`），点其中一枚，在**筛选条下面**再长出一组 chips（`.ia-chipgroup`）。

这样画出来有两个歧义：

- `.ia-filters` 是 sticky、满宽、自带底与下边框；chips 在它**外面**，所以落在这条边框**下面**、
  和网格共用正文底色 —— 看上去像「条目区里多出来一排筛选标签」；
- 条目从 chips 下方开始，chips 展开时会把网格顶下去，闭合时又弹回来（条目位置跳两次）。

用户 2026-12-09：

> 「棋子图鉴那里，过滤 tag 应该和过滤列表在一起，而不是在图鉴条目区。」

## 2. 改法

`.ia-chipgroup` 挪到 `.ia-filters` 内部、紧跟在 `.ia-pills` 后面：

```html
<div class="ia-filters">
  <span class="ia-pills"> … 等阶 / 核心 / 附加 三枚胶囊 … </span>
  <div v-if="chessOpenGroup" class="ia-chipgroup"> … chips … </div>
</div>
```

```css
.ia-chipgroup {
  flex: 1 1 100%;      /* 筛选条的第二行：整行落在胶囊下面 */
  display: flex;
  flex-wrap: wrap;     /* 换行铺开，不横滚（同一类筛选还是全看得见） */
  align-items: center;
  gap: 4px 3px;
  padding: 6px 0 0;
}
```

`flex-basis: 100%` 是这套布局的关键：`.ia-filters` 本身是 `display: flex; flex-wrap: wrap`，
100% 的基准宽逼它换行，于是 chips 成为同一条筛选条的**第二行**，继承它的底、边框与 `sticky`。

## 3. 代价与边界

- **展开时整条一起 sticky**：筛选条本来就是 `position: sticky; top: 0`，chips 变成它的子节点后
  也跟着钉住（展开时 sticky 高度 = 40px + chips 那几行）。收起后回到 40px，不吃正文高度；
- 条目区仍然只被「顶下去」一次（展开的那一刻），不再是「脱离筛选条、和条目挤在同一层」；
- 三组筛选的口径一个字不改：等阶单选、核心 / 附加组内多选取**交集**，「无核心」与具体阵营互斥
  （ADR-0092 §8）。

## 4. 验证

- `scripts/verify_hud.mjs`：`.ia-chipgroup` 必须 `flex: 1 1 100%`、换行、自身不 sticky，并且
  chipgroup 的 `</div>` 之后紧跟筛选条自己的 `</div>`（= 它确实夹在 `.ia-filters` 里），再往后才是
  `<ChessDex>`；
- 实机：点「附加」→ chips 落在胶囊下面、与胶囊同一块底、同一条下边框，网格从筛选条下面开始；
  滚动时胶囊连同 chips 一起钉在顶部；再点一次收起，筛选条回到 40px。

## 5. 不改什么

- 敌人图鉴的 `.ia-filters`（类型 chips 直接铺在条里，本来就是一体的）不动；
- 工具栏（计数 / 清空 / 网格-列表切换）不动，`清空` 仍在展开的 chips 行右侧；
- 筛选条件本身、`ChessDex` 的受控 props 与网格 / 列表版式不动。
