<script setup lang="ts">
/**
 * 游戏画面上的路线覆盖层（`hud-overlay`，`docs/adr/0071`）。
 *
 * 用户 2026-12-03：「准备阶段，点击当回合的飞行怪卡片上的路线按钮，就直接在游戏画面上搞一个
 * 透明的覆盖层，用标定的数据将路线直接显示在游戏画面上」。
 *
 * 这一窗只画：坐标是**底图像素**（910×512 那套），经载荷里的**单应矩阵**（底图像素 → 归一化
 * 客户区）投到窗口上。所以它不需要知道标定、不需要知道游戏分辨率 —— 窗口本身就是游戏客户区，
 * 按视口比例铺即可。窗口是点击穿透的，DOM 这边再挂一层 `pointer-events: none` 兜底。
 *
 * 为什么是单应而不是「缩放 + 平移」：准备阶段的相机会为下方商店让位（拉远 / 上移），
 * 与 PRTS 那张实机图不是同一机位 —— 相似变换只能对上其中一块，投出来整体偏。单应 8 个自由度
 * 正好描述「同一块棋盘平面在不同机位下的成像」。
 *
 * ⚠️ 原来的「四点标定 / 微调」面板（ADR-0120）已删除（ADR-0124）：实机里太不稳，
 * 改成 HUD 里按截图键采图、离线定常量。这一窗现在**只画线，不吃鼠标**。
 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, type RouteOverlayPayload } from "../api";

const payload = ref<RouteOverlayPayload | null>(null);
/** 视口尺寸（CSS px）：窗口就是游戏客户区，归一化坐标乘它才是屏幕位置 */
const vw = ref(1);
const vh = ref(1);
let unlisten: UnlistenFn | null = null;

function readViewport() {
  vw.value = Math.max(1, window.innerWidth);
  vh.value = Math.max(1, window.innerHeight);
}

onMounted(async () => {
  readViewport();
  window.addEventListener("resize", readViewport);
  unlisten = await listen<RouteOverlayPayload>("route-overlay", (e) => {
    payload.value = e.payload;
  });
  // 建窗比事件晚一步时（或重载页面）靠快照补一次
  const snap = await api.routeOverlayState().catch(() => null);
  if (snap?.payload) payload.value = snap.payload;
});

onUnmounted(() => {
  window.removeEventListener("resize", readViewport);
  unlisten?.();
  unlisten = null;
});

/** 底图像素 → 窗口 CSS 像素（单应投影） */
function project(x: number, y: number): [number, number] {
  const h = payload.value?.homography;
  if (!h || h.length !== 9) return [0, 0];
  const d = h[6] * x + h[7] * y + h[8];
  if (Math.abs(d) < 1e-9) return [0, 0];
  const u = (h[0] * x + h[1] * y + h[2]) / d;
  const v = (h[3] * x + h[4] * y + h[5]) / d;
  return [u * vw.value, v * vh.value];
}

function pts(points: [number, number][]): string {
  return points.map(([x, y]) => project(x, y).map((n) => n.toFixed(1)).join(",")).join(" ");
}

/** 线宽跟着窗口走：底图 910 宽时的 3 px 在 2560 屏上约 8 px，细了看不见、粗了糊住格子 */
const k = computed(() => vw.value / 910);
const halo = computed(() => 6 * k.value);
const line = computed(() => 3 * k.value);
const dash = computed(() => `${(9 * k.value).toFixed(1)} ${(7 * k.value).toFixed(1)}`);
const dot = computed(() => 6 * k.value);
const svgBox = computed(() => `0 0 ${vw.value} ${vh.value}`);
</script>

<template>
  <div v-if="payload && payload.homography.length === 9" class="ov">
    <svg :viewBox="svgBox" preserveAspectRatio="none">
      <!-- 先铺一层深色描边：实机图很亮（雪地 / 街道），细线在上面几乎看不见 -->
      <polyline
        v-for="(s, i) in payload.strokes"
        :key="'h' + i"
        :points="pts(s.points)"
        fill="none"
        stroke="#0b0d12"
        stroke-opacity="0.55"
        :stroke-width="halo"
        :stroke-dasharray="s.dashed ? dash : undefined"
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      <polyline
        v-for="(s, i) in payload.strokes"
        :key="'c' + i"
        :points="pts(s.points)"
        fill="none"
        :stroke="s.color"
        :stroke-width="line"
        :stroke-dasharray="s.dashed ? dash : undefined"
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      <!-- 原地不动的路线（首领）：标一枚点 -->
      <circle
        v-for="(m, i) in payload.markers"
        :key="'m' + i"
        :cx="project(m.x, m.y)[0]"
        :cy="project(m.x, m.y)[1]"
        :r="dot"
        :fill="m.color"
        stroke="#0b0d12"
        :stroke-width="line"
      />
    </svg>
  </div>
</template>

<style scoped>
/* 整窗透明：只在游戏画面上留几条线 */
:global(html[data-window="hud-overlay"]),
:global(html[data-window="hud-overlay"] body) {
  background: transparent;
}

.ov {
  position: fixed;
  inset: 0;
  pointer-events: none;
}

.ov svg {
  display: block;
  width: 100%;
  height: 100%;
  overflow: visible;
}
</style>
