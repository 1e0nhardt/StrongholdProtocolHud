<script setup lang="ts">
import { computed } from "vue";
import { tokenizeRichText } from "../richText";
import type { RichTextData } from "../dataTypes";

const props = defineProps<{
  text: string;
  data: RichTextData | null;
}>();

const tokens = computed(() => {
  if (!props.text) return [];
  return tokenizeRichText(
    props.text,
    props.data?.richTextStyles ?? {},
    props.data?.termDescriptionDict ?? {},
  );
});
</script>

<template>
  <span class="rich-text">
    <template v-for="(tok, i) in tokens" :key="i">
      <br v-if="tok.newline" />
      <span
        v-else
        :style="tok.color ? { color: tok.color } : undefined"
        :class="{ 'rt-term': tok.underline }"
        :title="tok.tooltip || undefined"
      >{{ tok.text }}</span>
    </template>
  </span>
</template>

<style scoped>
.rich-text {
  white-space: pre-wrap;
  word-break: break-word;
}
.rt-term {
  text-decoration: underline;
  text-underline-offset: 3px;
  cursor: help;
}
</style>
