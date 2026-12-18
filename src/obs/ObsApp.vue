<script setup lang="ts">
/**
 * OBS 浏览器源的页面根（ADR-0226）。
 *
 * 实况看板直接挂桌面端的 `HudApp`（运行期由 `runtime.ts` 分流到本地只读服务），
 * 下面接直播专用排版的趣味数据。没有对局时整块看板隐藏，只留趣味数据。
 * URL 带中控台参数时再接上页面控制通道（ADR-0228），只改折叠视图。
 */
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import HudApp from "../components/HudApp.vue";
import ObsFun from "./ObsFun.vue";
import { obsState } from "./bridge";
import { liveBoardVisibleOf } from "../obsFun";
import { startLiveControl } from "./liveControl";

const showBoard = computed(() =>
  liveBoardVisibleOf(obsState.value?.live, obsState.value?.hudRun),
);

const hudRef = ref<InstanceType<typeof HudApp> | null>(null);
let stopControl: (() => void) | null = null;

onMounted(() => {
  if (hudRef.value) stopControl = startLiveControl(hudRef.value);
});

onBeforeUnmount(() => {
  stopControl?.();
  stopControl = null;
});
</script>

<template>
  <div class="obs-root">
    <div v-show="showBoard" class="obs-live"><HudApp ref="hudRef" /></div>
    <ObsFun />
  </div>
</template>
