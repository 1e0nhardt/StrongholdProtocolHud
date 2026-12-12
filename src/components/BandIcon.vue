<script setup lang="ts">
/**
 * 开局策略的客户端图标（ADR-0114）。
 *
 * `autochess_bands.json` 每条策略带 `bandIconId`（`icon_wang` / `icon_ducklord` …），
 * 贴图是客户端 `ui/autochess` 里的 180×180 策略卡面，落在 `public/ui/autochess/band/`。
 * 它**不进 `_manifest.json`**（那份台账由旧仓图标脚本生成，暂不含 band），所以这里直接按文件名读；
 * 文件缺失 / 加载失败就退成策略名首字，不画破图。
 *
 * 历史条目用它替代原来「我的策略 XX」那行文字（ADR-0114）。
 */
import { computed, ref, watch } from "vue";

const props = withDefaults(
  defineProps<{
    /** `Band.bandIconId`（`icon_*`）；空 = 没读到策略 */
    iconId?: string | null;
    /** 策略名（悬停与首字回落用） */
    name?: string;
    size?: number;
  }>(),
  { iconId: null, name: "", size: 56 },
);

const failed = ref(false);
watch(
  () => props.iconId,
  () => {
    failed.value = false;
  },
);

/**
 * dev 下 Vite 直接服务项目根，用 `/public/...` 取 —— 这样**后加进 public 的图不用重启
 * Vite**（它启动时缓存了 public 目录列表，`/ui/...` 对新文件会回 index.html）；
 * 构建后 public 被铺到站点根，走 `/ui/...`。
 */
const base = import.meta.env.DEV ? "/public" : "";
const src = computed(() =>
  props.iconId ? `${base}/ui/autochess/band/${props.iconId}.png` : "",
);
/** 首字：去掉「“追随者们”」这类引号再取第一个字 */
const letter = computed(() => (props.name || "?").replace(/^[“"']|[”"']$/g, "").slice(0, 1));
const boxStyle = computed(() => ({ width: `${props.size}px`, height: `${props.size}px` }));
</script>

<template>
  <span
    class="band-icon"
    :style="boxStyle"
    :title="name ? `我的策略：${name}` : '我的策略未读到'"
  >
    <img v-if="src && !failed" class="band-icon-img" :src="src" alt="" @error="failed = true" />
    <b v-else class="band-icon-letter">{{ letter }}</b>
  </span>
</template>

<style scoped>
.band-icon {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  border: 1px solid var(--ia-line-3, #343b44);
  border-radius: 50%;
  /* 卡面本身是「深色彩稿 + 半透明青色罩」：垫信息窗的暗底，再提亮一档，
     人像就浮出来；直接铺白底会在深色列表里留一块刺眼的白。 */
  background: var(--ia-raise, #1f232a);
}
.band-icon-img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.band-icon-letter {
  color: var(--ia-text-2, #a7aeb8);
  font-size: 13px;
  font-weight: 600;
}
</style>
