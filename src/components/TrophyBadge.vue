<script setup lang="ts">
/**
 * 本局奖杯（ADR-0165）：**图标 + 数字**，不写「奖杯」、不加「+」。
 *
 * 图标不是手画线稿：从客户端 `autochess-ui/icon_trophy.png` 裁掉外框、把 50% 白掩码的
 * alpha 归一到 255，再把主体 alpha 拉平（只留边缘过渡）—— 否则深色底上杯脚会发黑，
 * 游戏里那半截是靠材质补光的，纯色 mask 补不了。成品在 `src/assets/trophy.png`，CSS `mask` 染金。
 *
 * `count` 是 `Records.trophy` / 历史摘要里的 `trophy`；老存档没有这一格（`0` / `null`）就不画。
 */
import trophyUrl from "../assets/trophy.png";

withDefaults(defineProps<{ count: number; size?: number }>(), { size: 11 });

const maskStyle = {
  maskImage: `url('${trophyUrl}')`,
  webkitMaskImage: `url('${trophyUrl}')`,
};
</script>

<template>
  <span
    v-if="count > 0"
    class="trophy"
    role="img"
    :aria-label="`奖杯 ${count}`"
    :title="`本局奖杯 ${count}`"
    :style="{ fontSize: `${size}px` }"
  >
    <span class="trophy-ico" :style="maskStyle" aria-hidden="true" />
    <span class="trophy-num">{{ count }}</span>
  </span>
</template>

<style scoped>
.trophy {
  display: inline-flex;
  align-items: center;
  gap: 0.22em;
  flex: none;
  color: var(--ak-gold, #f2b62e);
  font-variant-numeric: tabular-nums;
  line-height: 1;
  white-space: nowrap;
}
.trophy-ico {
  display: block;
  width: 0.85em;
  height: 0.85em;
  flex: none;
  background-color: currentColor;
  mask-size: contain;
  mask-repeat: no-repeat;
  mask-position: center;
  -webkit-mask-size: contain;
  -webkit-mask-repeat: no-repeat;
  -webkit-mask-position: center;
}
.trophy-num {
  font-weight: 650;
  letter-spacing: 0.01em;
}
</style>
