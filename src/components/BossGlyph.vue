<script setup lang="ts">
/**
 * 首领 / 隐藏首领的客户端徽记（ADR-0110）。
 *
 * 客户端那两枚贴图是整张 61×64 / 64×62 的图，徽记本体（alpha > 128）只占中间 31×31 / 29×26，
 * 四周还烘了一圈黑影。直接按原图缩到 13~14px，图形只剩 6~7px —— 看不清，而且两枚图形
 * 本身的宽高也不一样。这里按各自徽记的包围盒裁出来、再铺满同一个方框：
 *   · 原图的光晕不进 chip；
 *   · 两枚徽记落在同一个 S×S 盒里，视觉大小一致。
 *
 * 包围盒是这两张源图的固定几何（`public/ui/autochess/boss/boss.png` / `hidden.png`），
 * 换图时才需要重算；查不到图就什么都不画（与 `HudIcon` 同一口径）。
 */
import { computed } from "vue";
import { hudIcon, hudIconUrl } from "../autochessUiIcons";

const props = withDefaults(defineProps<{ kind: "boss" | "hidden"; size?: number }>(), { size: 18 });

/** 源图尺寸 + 徽记包围盒（四周各留 1px 给抗锯齿） */
type Crop = { w: number; h: number; x: number; y: number; cw: number; ch: number };
const CROP: Record<"boss" | "hidden", Crop> = {
  boss: { w: 61, h: 64, x: 14, y: 17, cw: 33, ch: 33 },
  hidden: { w: 64, h: 62, x: 16, y: 18, cw: 31, ch: 28 },
};

const icon = computed(() => hudIcon("boss", props.kind));
const url = computed(() => (icon.value ? hudIconUrl(icon.value) : ""));
const boxStyle = computed(() => ({ width: `${props.size}px`, height: `${props.size}px` }));
/** 把包围盒映射到 S×S：图放大到 `w * S / cw` × `h * S / ch`，再按包围盒左上角偏移 */
const imgStyle = computed(() => {
  const c = CROP[props.kind];
  const kx = props.size / c.cw;
  const ky = props.size / c.ch;
  return {
    width: `${c.w * kx}px`,
    height: `${c.h * ky}px`,
    left: `${-c.x * kx}px`,
    top: `${-c.y * ky}px`,
  };
});
</script>

<template>
  <span class="boss-glyph" :style="boxStyle">
    <img v-if="url" class="boss-glyph-img" :src="url" alt="" :style="imgStyle" />
  </span>
</template>

<style scoped>
.boss-glyph {
  position: relative;
  display: inline-block;
  flex: none;
  overflow: hidden;
}
.boss-glyph-img {
  position: absolute;
  display: block;
  max-width: none;
}
</style>
