<script setup lang="ts">
/**
 * 直播源的两项记录趣味数据（ADR-0226 §5）：
 *   · 驮兽储蓄罐的平均金币收益（已保存对局 + 本局已确认的使用；按次平均）；
 *   · 本局兜漏（每位玩家「兜 / 漏」+ 合计；别人 P#，自己昵称）。
 *
 * 口径都在 `src/obsFun.ts`（纯内核，verify 直接测）；这里只管取数与显示。
 */
import { computed, onMounted, ref } from "vue";
import { dataApi } from "@kit/data";
import type { ChessesFile } from "@kit/dataTypes";
import { obsState } from "./bridge";
import {
  coinAverageOf,
  coinItemIdsOf,
  coinSamplesOfRecords,
  matchCoverLeakOf,
} from "../obsFun";

const chessFile = ref<ChessesFile | null>(null);
const chessTried = ref(false);
onMounted(async () => {
  try {
    chessFile.value = await dataApi.chesses();
  } catch {
    // 静态数据拿不到：金币卡没有名字可对，按钮不显示平均（不编）
  } finally {
    chessTried.value = true;
  }
});

const coin = computed(() => {
  const state = obsState.value;
  if (!state || !chessFile.value) return null;
  const samples = [
    ...(state.fun?.coinSamples ?? []),
    ...coinSamplesOfRecords(state.live?.records),
  ];
  return coinAverageOf(samples, coinItemIdsOf(chessFile.value));
});

const match = computed(() => {
  const live = obsState.value?.live;
  if (!live) return null;
  return matchCoverLeakOf(live.records ?? null, live.scene?.selfIndex ?? 0);
});
</script>

<template>
  <section class="obs-fun">
    <div class="obs-card">
      <div class="obs-card-h">
        <b>驮兽储蓄罐</b>
        <span class="obs-card-end">{{ coin ? `${coin.count} 次确认` : "" }}</span>
      </div>
      <div v-if="coin" class="obs-coin">
        <span class="obs-coin-k">平均</span>
        <b class="obs-coin-v">+{{ coin.avg.toFixed(1) }}</b>
        <span class="obs-coin-u">资金</span>
      </div>
      <div v-else class="obs-empty">
        {{ !chessTried ? "…" : !chessFile ? "—" : "暂无记录" }}
      </div>
    </div>

    <div v-if="match" class="obs-card">
      <div class="obs-card-h">
        <b>本局兜漏</b>
        <span class="obs-card-end">
          合计 兜 {{ match.coverTotal ?? "—" }} · 漏 {{ match.leaksTotal
          }}{{ match.leaksTop ? "+" : "" }}
        </span>
      </div>
      <div class="obs-rows">
        <div v-for="p in match.players" :key="p.index" class="obs-prow" :class="{ me: p.self }">
          <span class="obs-who" :title="p.label">{{ p.label }}</span>
          <span class="obs-cell">兜 <b>{{ p.cover ?? "—" }}</b></span>
          <span class="obs-cell">漏 <b>{{ p.leaks }}{{ p.leakTop ? "+" : "" }}</b></span>
        </div>
      </div>
    </div>
  </section>
</template>
