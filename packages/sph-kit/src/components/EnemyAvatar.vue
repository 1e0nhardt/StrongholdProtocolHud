<script setup lang="ts">
/**
 * 敌人头像（**带候选链回落**）。
 *
 * 关卡文件里那些**逐关变体**没有自己的图：`enemy_2133_shdopl_lancer` / `_sword` / `_2` 这类
 * （伪装成不同单位的空值体）在 `public/enemy/` 里查不到，只有基座 `enemy_2133_shdopl.png`。
 * 按内核 `enemyIconIds()` 给的候选链逐个试（`@error` 往后走一格），全都 404 才退成首字方块
 * ——绝不留破图，也绝不拿错图顶替。
 *
 * ⚠️ 2026-10-30 之前播放器 / 时间轴 / 概率块都是直接 `/enemy/<id>.png`，变体一律显示成
 * 「破图 + alt 文字」——用户看到的地图上那一圈「空值体」三个字就是它（alt 文本）。
 * 现在三处统一走这个组件。
 *
 * 用法：`<EnemyAvatar id="enemy_2133_shdopl_sword" :name="空值体" class="badge" />`
 * 传进来的 `class` 会落到根元素上（Vue 的属性透传），所以调用方的 `.badge` / `.mk-disg` 这些样式照旧生效。
 */
import { computed, ref, watch } from "vue";
import { enemyIconIds } from "../enemyIcon";

const props = defineProps<{
  id: string;
  /** 候选全 404 时显示的首字（一般传敌人名） */
  name?: string;
}>();

/** 现在试到候选链里的第几个 */
const step = ref(0);
const chain = computed(() => enemyIconIds(props.id));
const src = computed(() => {
  const i = Math.min(step.value, chain.value.length - 1);
  return `/enemy/${chain.value[i]}.png`;
});
/** 候选链走完了：这一关这个 id 连基座都没图 */
const dead = computed(() => step.value >= chain.value.length);

// 换 id（切关卡 / 换敌人）时从头再试
watch(
  () => props.id,
  () => {
    step.value = 0;
  },
);
</script>

<template>
  <img v-if="!dead" class="enemy-avatar" :src="src" alt="" @error="step += 1" />
  <span v-else class="enemy-avatar enemy-avatar-letter" :title="name ?? id">{{ (name ?? id).slice(0, 2) }}</span>
</template>

<style scoped>
.enemy-avatar-letter {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  font-size: 0.62em;
  line-height: 1;
  color: #9fb0c6;
  overflow: hidden;
}
</style>
