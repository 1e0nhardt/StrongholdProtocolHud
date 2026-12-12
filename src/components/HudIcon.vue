<script setup lang="ts">
/**
 * HUD 里的一枚**客户端图标**（口径见 `src/autochessUiIcons.ts`）。
 *
 * 两种情况收在一个组件里：
 *   · 原色图（类型图标 / 关闭 / 橙箭头 / 模式徽章 / 首领）→ `<img>`，`size` 同时给宽高；
 *   · **白掩码**（盟约字形 / 区块标题 / 锁 / 返回箭头）→ `<span>` + `background: currentColor`
 *     + `mask`，颜色**跟着文字走** —— 可用时是金色、禁用时自动变灰，不用为重导一遍一套灰图。
 *
 * 查不到图时**什么都不渲染**：缺的那几个（4 个盟约 / 2 个特训类型）本来就没有源图，
 * 缺图只写文字，不留占位框。
 */
import { computed } from "vue";
import { hudIcon, hudIconUrl } from "../autochessUiIcons";

const props = withDefaults(
  defineProps<{
    kind: string;
    name?: string | null;
    size?: number;
    flip?: boolean;
    /** 额外变换（盟约字形的逐张微调：`translate(...) scale(...)`） */
    transform?: string;
  }>(),
  { name: null, size: 14, flip: false, transform: undefined },
);

const icon = computed(() => hudIcon(props.kind, props.name));
const url = computed(() => (icon.value ? hudIconUrl(icon.value) : ""));
/** 变换：逐张微调 + 朝向翻转合成一次（两个都要作用在同一元素上） */
const flipStyle = computed(
  () => [props.transform, props.flip ? "scaleX(-1)" : null].filter(Boolean).join(" ") || undefined,
);
const box = computed(() => ({ width: `${props.size}px`, height: `${props.size}px` }));
const maskStyle = computed(() => ({
  ...box.value,
  maskImage: `url('${url.value}')`,
  webkitMaskImage: `url('${url.value}')`,
  transform: flipStyle.value,
}));
</script>

<template>
  <img
    v-if="icon && !icon.mask"
    class="hud-ico"
    :src="url"
    :style="{ ...box, transform: flipStyle }"
    alt=""
  />
  <span v-else-if="icon" class="hud-ico mask" :style="maskStyle" />
</template>

<style scoped>
.hud-ico {
  display: inline-block;
  flex: none;
  object-fit: contain;
  vertical-align: -0.12em;
}
/* 白掩码：底色取 `currentColor`，形状由掩码给 —— 于是它天然跟着文字的金 / 灰变 */
.hud-ico.mask {
  background-color: currentColor;
  mask-size: contain;
  mask-repeat: no-repeat;
  mask-position: center;
  -webkit-mask-size: contain;
  -webkit-mask-repeat: no-repeat;
  -webkit-mask-position: center;
}
</style>
