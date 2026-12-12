<script setup lang="ts">
/**
 * 对局历史的**列表**（ADR-0065 / ADR-0109 / ADR-0111）：记录块切到「历史」时的第一屏。
 *
 * 一行只回答四件事：**时间 / 我的策略（图标）/ 首领（含隐藏首领）/ 特训类型**。
 * 玩家与血量、战场、规模、结算都在详情里，列表不重复（ADR-0111）；删除占右上角。
 * 首领与特训**各占一行**，策略用 `bandIconId` 对应的客户端图标放在它们右侧（ADR-0114），
 * 特训类型图标 18px；首领 / 隐藏首领走裁切后的客户端徽记。
 *
 * 只做四件事：读列表、按天分组画行、点一行交给宿主去读整份、删 / 打开目录这一类磁盘操作。
 * **不碰卡片** —— 详情是宿主（`HudApp.vue`）用现有的玩家卡片画的，这里连 `records` 都不读。
 *
 * 列表里能点的东西只有两样：整行（打开）、`删除`。窗口是 `focusable: false` 的，
 * 没有输入框、也没有键盘操作 —— 所以这里不做搜索，行内也不放需要输入的控件。
 */
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { api } from "../api";
import { clockOf } from "../hudRecords";
import BossGlyph from "./BossGlyph.vue";
import BandIcon from "./BandIcon.vue";
import HudIcon from "./HudIcon.vue";
import TrophyBadge from "./TrophyBadge.vue";
import {
  countTextOf,
  fileTipOf,
  groupByDay,
  settleFailed,
  settleTextOf,
  sortMatches,
  type HistoryIndex,
  type MatchPlayerBrief,
  type MatchSummary,
} from "../matchHistory";

/** 一类特训的展示形状（宿主从 `enemyTypeDatas` 查好传进来） */
interface HistoryTypeInfo {
  type: string;
  name: string;
  short: string;
  icon: string;
}

/** 一条策略的展示形状（宿主从 `autochess_bands.json` 查好传进来） */
interface HistoryBandInfo {
  name: string;
  /** `Band.bandIconId`（`icon_*`）；空 = 没有图，`BandIcon` 退成首字 */
  iconId: string | null;
}

const props = defineProps<{
  /** 变了就重新扫一遍（宿主在「这一局刚落盘」时 +1） */
  reloadTick?: number;
  /** 首领 id → 名字（宿主传 `bossName`）；不传就照实写 id */
  bossOf?: (id: string) => string;
  /** 策略 id → 名字 + 图标（宿主传 `bandInfoOf`）；不传就照实写 id */
  bandOf?: (id: string) => HistoryBandInfo | null;
  /** 特训类型 → 名字 + 图标（宿主传 `enemyTypeInfo`）；不传就照实写类型 id */
  typeOf?: (type: string) => HistoryTypeInfo | null;
}>();

const emit = defineEmits<{
  /** 点了某一行：宿主去 `historyGet` 并切到详情 */
  (e: "open", match: MatchSummary): void;
}>();

const loading = ref(true);
const error = ref("");
const index = ref<HistoryIndex | null>(null);
/** 现在时刻（分组标题「今天 / 昨天」用；每次加载刷新一次就够） */
const nowSec = ref(Math.floor(Date.now() / 1000));
/** 等第二次点击确认删除的那一行（文件） */
const pendingDelete = ref("");
/** 正在删的那一行（防连点） */
const deleting = ref("");
let deleteTimer = 0;

const matches = computed(() => sortMatches(index.value?.matches ?? []));
const days = computed(() => groupByDay(matches.value, nowSec.value));
const countText = computed(() => countTextOf(matches.value));
const dirTip = computed(() => index.value?.dir ?? "");

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** 「自己」是四位里的哪一个（Rust 摘要已经给了 `me`，旧后端 / 摘要缺项时退回 `selfIndex`） */
function selfOf(m: MatchSummary): MatchPlayerBrief | null {
  return m.players.find((p) => p.me) ?? m.players.find((p) => p.index === m.selfIndex) ?? null;
}

/** 我的策略：id 查不到名字就照实写 id；图标随名字一起回（`BandIcon` 自己处理缺图） */
function myBandOf(m: MatchSummary): HistoryBandInfo | null {
  const band = selfOf(m)?.band;
  if (!band) return null;
  return props.bandOf ? props.bandOf(band) : { name: band, iconId: null };
}

function bossNameOf(m: MatchSummary): string {
  return m.bossId ? (props.bossOf ? props.bossOf(m.bossId) : m.bossId) : "";
}

function hiddenBossNameOf(m: MatchSummary): string {
  return m.hiddenBossId ? (props.bossOf ? props.bossOf(m.hiddenBossId) : m.hiddenBossId) : "";
}

/** 本局抽中的特训类型（图标 + 短名；数据缺项时只写类型 id） */
function typeRowsOf(m: MatchSummary): HistoryTypeInfo[] {
  return (m.enemyTypes ?? []).map((t) => {
    const info = props.typeOf ? props.typeOf(t) : null;
    return info ?? { type: t, name: t, short: t, icon: "" };
  });
}

async function load(): Promise<void> {
  loading.value = true;
  error.value = "";
  try {
    nowSec.value = Math.floor(Date.now() / 1000);
    index.value = await api.historyList();
  } catch (e) {
    error.value = errText(e);
  } finally {
    loading.value = false;
  }
}

/** 一行点开：解析失败的那份没有详情可看（只有删除这一个出口） */
function open(m: MatchSummary): void {
  if (m.parseError) return;
  emit("open", m);
}

/** 第一次点 = 进入待确认，3 秒内再点一次才真删（没有弹窗可弹：窗口不抢焦点） */
function askDelete(m: MatchSummary): void {
  if (deleting.value) return;
  if (pendingDelete.value === m.file) {
    void doDelete(m);
    return;
  }
  pendingDelete.value = m.file;
  window.clearTimeout(deleteTimer);
  deleteTimer = window.setTimeout(() => {
    if (pendingDelete.value === m.file) pendingDelete.value = "";
  }, 3000);
}

async function doDelete(m: MatchSummary): Promise<void> {
  deleting.value = m.file;
  pendingDelete.value = "";
  error.value = "";
  try {
    await api.historyDelete(m.file);
  } catch (e) {
    error.value = `删不掉 ${m.file}：${errText(e)}`;
  } finally {
    deleting.value = "";
  }
  await load();
}

/** 在资源管理器里打开 matches\（不再按单份文件定位，ADR-0108） */
async function openDir(): Promise<void> {
  try {
    await api.historyReveal(null);
  } catch (e) {
    error.value = `打开文件夹失败：${errText(e)}`;
  }
}

onMounted(() => void load());
onUnmounted(() => window.clearTimeout(deleteTimer));
watch(
  () => props.reloadTick,
  () => void load(),
);
</script>

<template>
  <div class="hist">
    <p v-if="loading && !index" class="hud-empty">正在读对局记录…</p>

    <template v-else-if="error && !matches.length">
      <p class="hud-empty">
        读不了对局记录：{{ error }}
        <button class="hist-retry" @click="load">重试</button>
      </p>
    </template>

    <template v-else>
      <p v-if="!matches.length" class="hud-empty">还没有对局记录</p>

      <template v-else>
        <p v-if="error" class="hist-warn">{{ error }}</p>
        <div class="hist-list">
          <div v-for="day in days" :key="day.key" class="hist-day">
            <p class="hist-day-h">{{ day.label }}</p>

            <div
              v-for="m in day.items"
              :key="m.file"
              class="hist-row"
              :class="{ bad: !!m.parseError, busy: deleting === m.file }"
              role="button"
              :title="fileTipOf(m)"
              @click="open(m)"
            >
              <!-- 行首：时间 + 删除；下面两排各占一行 —— 首领（含隐藏）/ 特训，右端是策略图标 -->
              <div class="hist-top">
                <span class="hist-time">{{ clockOf(m.startedAt) || "时间未读到" }}</span>
                <!-- 结算结论（ADR-0174）：R14/R15 过没过；前 13 回合阵亡写死在哪一回合 -->
                <span v-if="settleTextOf(m.settle)" class="hist-settle" :class="{ fail: settleFailed(m.settle) }">{{ settleTextOf(m.settle) }}</span>
                <TrophyBadge v-if="m.trophy" :count="m.trophy" :size="14" />
                <span class="grow" />
                <!-- 解析失败不是「结果」：坏文件仍要能一眼认出、能删 -->
                <span v-if="m.parseError" class="hist-bad">解析失败</span>
                <button
                  class="hist-act danger"
                  :class="{ arming: pendingDelete === m.file }"
                  :title="pendingDelete === m.file ? '再点一次就删掉这份记录（不可恢复）' : '删除这份记录（需要点两次）'"
                  @click.stop="askDelete(m)"
                >
                  {{ pendingDelete === m.file ? "确认删" : "删除" }}
                </button>
              </div>

              <div class="hist-body">
                <div class="hist-left">
                  <!-- 首领 / 隐藏首领：单独一行 -->
                  <div class="hist-facts">
                    <span v-if="bossNameOf(m)" class="hist-fact boss" :title="`本局首领：${bossNameOf(m)}`">
                      <BossGlyph kind="boss" />{{ bossNameOf(m) }}
                    </span>
                    <span
                      v-if="hiddenBossNameOf(m)"
                      class="hist-fact hidden"
                      :title="`隐藏首领：${hiddenBossNameOf(m)}`"
                    >
                      <BossGlyph kind="hidden" />{{ hiddenBossNameOf(m) }}
                    </span>
                    <span v-if="!bossNameOf(m) && !hiddenBossNameOf(m)" class="hist-fact empty">
                      首领未读到
                    </span>
                  </div>

                  <!-- 特训类型：另起一行，图标比首领小一档 -->
                  <div class="hist-types">
                    <span v-for="t in typeRowsOf(m)" :key="t.type" class="hist-fact type" :title="t.name">
                      <HudIcon kind="type" :name="t.icon" :size="18" />{{ t.short }}
                    </span>
                    <span v-if="!typeRowsOf(m).length" class="hist-fact empty">特训未读到</span>
                  </div>
                </div>

                <!-- 策略不再写文字：用对应图标放在首领 / 特训右侧（ADR-0114） -->
                <BandIcon
                  class="hist-band"
                  :icon-id="myBandOf(m)?.iconId"
                  :name="myBandOf(m)?.name ?? ''"
                  :size="56"
                />
              </div>
            </div>
          </div>
        </div>

        <div class="hist-foot">
          <span class="hist-count">{{ countText }}</span>
          <span class="grow" />
          <button class="hist-dir" :title="dirTip ? `打开 ${dirTip}` : '打开对局记录目录'" @click="openDir">
            在文件夹中显示
          </button>
        </div>
      </template>
    </template>
  </div>
</template>

<style scoped>
/*
 * 信息窗里的历史列表（ADR-0092 的中性色语言，不再用方舟金 / 切角卡片）。
 * 行与行之间留 6px，靠底板 + 圆角分开；hover 只提亮一档，不做位移。
 */
.hist {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

/* 滚动交给信息窗的 `.ia-body`（ADR-0092 / ADR-0112）：这里**不再套一层固定高度的滚动区**。
   列表多长就多长，窗口的滚动条只有一条 —— 否则 61 局时会出现「框里滚 + 框外滚」两层。 */
.hist-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.hist-day {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.hist-day-h {
  margin: 6px 0 0;
  color: var(--ia-text-4, #565c66);
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.1em;
}
.hist-day:first-child .hist-day-h {
  margin-top: 0;
}

/* 一行 = 三排：时间 / 我的策略 / 结果；首领 / 隐藏首领 / 特训；玩家 + 战场 + 删除 */
.hist-row {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 9px 11px;
  border: 1px solid var(--ia-line-2, #2a2f36);
  border-radius: 8px;
  background: var(--ia-bg-1, #1a1d22);
  cursor: pointer;
  transition:
    border-color 0.12s,
    background 0.12s;
}
.hist-row:hover {
  border-color: var(--ia-line-3, #343b44);
  background: var(--ia-raise, #1f232a);
}
.hist-row.bad {
  border-color: #5a2a2a;
  cursor: default;
}
.hist-row.busy {
  opacity: 0.5;
}

.hist-top {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 8px;
  min-width: 0;
}

/* 首领 / 特训各占一排；右侧一枚策略图标（ADR-0114） */
.hist-body {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.hist-left {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
  flex: 1 1 auto;
}
.hist-types {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
  min-width: 0;
}
.hist-band {
  flex: none;
}

/* 时间是一行的锚点：最大、最亮的一格 */
.hist-time {
  flex: none;
  color: var(--ia-text, #e8eaee);
  font-size: 16px;
  font-weight: 650;
  font-variant-numeric: tabular-nums;
  letter-spacing: 0.01em;
}

/* 结算结论（ADR-0174）：R14/R15 过没过，跟时间同一行、比时间小一档 */
.hist-settle {
  flex: none;
  color: var(--ia-text-2, #b4bac4);
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
}
/* 没走完：折在 R14 / R15 或提前阵亡 —— 压成暗红，扫列表时一眼能分出来 */
.hist-settle.fail {
  color: #c06a6a;
}

/* 解析失败：坏文件仍要能一眼认出（列表里没有「结果」这一格了，ADR-0111） */
.hist-bad {
  flex: none;
  padding: 1px 6px;
  border: 1px solid #5a2a2a;
  border-radius: 5px;
  color: #e06666;
  font-size: 10px;
  white-space: nowrap;
}

/* 首领 / 隐藏首领 / 特训：facts 行，图标 + 名字；隐藏首领用强调色区分 */
.hist-facts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
  min-width: 0;
}
.hist-fact {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 7px 0 5px;
  border-radius: 6px;
  background: rgba(255, 255, 255, 0.045);
  color: var(--ia-text-2, #a7aeb8);
  font-size: 10.5px;
  white-space: nowrap;
}
.hist-fact.boss {
  color: var(--ia-text, #e8eaee);
}
.hist-fact.hidden {
  color: var(--ia-accent, #9fb4cc);
}
.hist-fact.type {
  border: 1px solid var(--ia-line-2, #2a2f36);
  background: transparent;
  color: var(--ia-text-3, #737a85);
}
.hist-fact.empty {
  background: transparent;
  color: var(--ia-text-4, #565c66);
}

/* 删除：占原来「结算」那一格（ADR-0111）；平时低调，hover / 上膛才转红 */
.hist-act {
  flex: none;
  height: 24px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-3, #737a85);
  font: inherit;
  font-size: 10.5px;
  line-height: 1;
  cursor: pointer;
}
.hist-act:hover {
  background: var(--ia-line-2, #2a2f36);
  color: var(--ia-text-2, #a7aeb8);
}
.hist-act.danger:hover,
.hist-act.arming {
  background: rgba(224, 102, 102, 0.12);
  color: #e06666;
}

.hist-foot {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-top: 2px;
}
.hist-count {
  flex: none;
  color: var(--ia-text-4, #565c66);
  font-size: 10px;
  font-variant-numeric: tabular-nums;
}
.hist-dir {
  flex: none;
  height: 24px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-3, #737a85);
  font: inherit;
  font-size: 10.5px;
  cursor: pointer;
}
.hist-dir:hover {
  background: var(--ia-line-2, #2a2f36);
  color: var(--ia-text, #e8eaee);
}

.hist-retry {
  margin-left: 6px;
  padding: 0 6px;
  border: 1px solid var(--ia-line-2, #2a2f36);
  border-radius: 5px;
  background: none;
  color: var(--ia-text, #e8eaee);
  font: inherit;
  font-size: 10.5px;
  cursor: pointer;
}
.hist-warn {
  margin: 0;
  padding: 6px 8px;
  border-left: 2px solid #7a2a2a;
  border-radius: 4px;
  background: rgba(224, 102, 102, 0.08);
  color: #e06666;
  font-size: 10.5px;
  overflow-wrap: anywhere;
}
.grow {
  flex: 1 1 auto;
  min-width: 0;
}
</style>
