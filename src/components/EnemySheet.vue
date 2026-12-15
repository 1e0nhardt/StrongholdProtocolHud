<script setup lang="ts">
/**
 * 敌人情报卡（图鉴口径）—— 从 arknights_actool 的 `EnemySheet` 搬来，**去掉「登场」与
 * 「敌人模型」两块**（HUD 里那两块没有数据，也撑不进 360 宽的小卡）。
 *
 * 页签（用户 2026-12-05）：
 *   · `级别 N` = **图鉴原值**（四维不乘卫戍协议的回合 / 模式加成）；
 *   · 末位 `回合 N` = 当前回合加成后的数据 —— 只有「从当回合敌人 / 首领卡」进来才有这一页，
 *     并且默认停在这一页；从**图鉴**进来时不加这一页、默认级别 0。
 *
 * 结构对齐 PRTS 敌人页（同 actool）：
 *   1. 顶部信息框：种类 / 地位级别 / 攻击性 / 行动方式 + 图鉴描述（取级别 0）
 *   2. 能力（`abilityList`，按 `format` 画圆点 / × / 小标题）
 *   3. 级别页签：每级一张表 —— 地位 / 种类 / 攻击方式 / 行动方式 / 生命自回速度、该级描述、
 *      四维 + 攻击半径 / 重量 / 移速 / 攻击间隔 / 元素抗性 / 损伤抵抗 / 嘲讽 / 目标价值、异常抗性
 *   4. 天赋 / 技能（enemy_database 原始机器参数，原样 JSON）
 *   5. 相关敌人（`linkEnemies`，可跳转；不在图鉴里的只显示、不可点）
 */
import { computed, ref, watch } from "vue";
import type { EnemyDetail } from "@kit/dataTypes";
import type { GarrisonInfo, RichTextData } from "../types";
import RichText from "@kit/components/RichText.vue";
import { scaledStats, type EnemyScale } from "../autochessScale";
import {
  OVERRIDE_BADGE,
  overrideCellsText,
  overrideSourceText,
  overrideTipText,
  type EnemyOverride,
} from "../enemyOverrides";
import {
  IMMUNITY_LABEL,
  LEVEL_TYPE_LABEL,
  MOTION_LABEL,
  abilityMarkerKind,
  attackKindOf,
  baseLevel,
  intText,
  labelOf,
  orDash,
  raceNameOf,
} from "@kit/enemyModel";
import { cleanEnemyName, fmtEnemyNumber } from "@kit/utils";

const props = defineProps<{
  enemy: EnemyDetail;
  races: Record<string, string>;
  constants: RichTextData | null;
  /** 本回合号（`null` = 从图鉴进来：不加「回合 N」页签） */
  round?: number | null;
  /** 本回合加成（`autochessScale`；没有表时 `null`） */
  scale?: EnemyScale | null;
  /** 首领的本局生命（`bossInfoDict[].bloodDataDict[mode]`；非首领 `null`） */
  blood?: number | null;
  /**
   * 这一回合的**关卡覆盖值**（ADR-0205）：白值先吃它、再乘回合倍率。
   * 只有「回合 N」那一页用；级别页仍是图鉴原值，传了也不影响。
   */
  override?: EnemyOverride | null;
  /**
   * **首领在卫戍协议里的实际数据**（ADR-0121）：详情页单开一块「卫戍数据」。
   * 非首领 / 表里没有 → `null`，整块不画。
   */
  garrison?: GarrisonInfo | null;
}>();

/** 「相关敌人」点开某个目标（父组件决定跳到哪） */
const emit = defineEmits<{ select: [id: string] }>();

/** 有没有「回合 N」这一页：只有从当回合的敌人 / 首领卡进来才有 */
const showRound = computed(() => props.round != null && props.round > 0);

const levelIndex = ref(showRound.value ? props.enemy.levels.length : 0);
// 换敌人时回到默认页（当回合入口 = 回合页；图鉴入口 = 级别 0）
watch(
  () => props.enemy.id,
  () => {
    levelIndex.value = showRound.value ? props.enemy.levels.length : 0;
  },
);
// 回合页签消失（对局结束 / 换到图鉴入口）时别停在一个不存在的页上
watch(showRound, (v) => {
  if (!v && levelIndex.value >= props.enemy.levels.length) levelIndex.value = 0;
});

const top = computed(() => baseLevel(props.enemy));
/** 回合页签是不是当前页 */
const isRound = computed(() => showRound.value && levelIndex.value >= props.enemy.levels.length);
/** 当前页对应的级别：回合页按级别 0 的四维加成（与原先的紧凑卡同口径） */
const shownLevel = computed(() =>
  isRound.value ? top.value : props.enemy.levels[Math.min(levelIndex.value, props.enemy.levels.length - 1)],
);

const topRace = computed(() => raceNameOf(top.value, props.races));
const topAttack = computed(() => attackKindOf(props.enemy, top.value));
const topMotion = computed(() => labelOf(MOTION_LABEL, top.value.motion));

const abilities = computed(() =>
  props.enemy.abilities.map((a) => ({
    text: a.text,
    format: a.format,
    marker: abilityMarkerKind(a.format, a.text),
  })),
);

const immunities = computed(() => shownLevel.value.immunities.map((f) => IMMUNITY_LABEL[f] ?? f));

/** 「回合 N」那一页才吃覆盖值（级别页是图鉴原值，不该被关卡数盖掉） */
const roundOverride = computed(() => (isRound.value ? (props.override ?? null) : null));

/** 回合页的四维：生命 / 攻击乘当回合倍率（首领生命取本局生命），防御 / 法抗不动；
 *  白值先吃关卡覆盖（ADR-0205） */
const scaled = computed(() =>
  scaledStats(shownLevel.value, props.scale ?? null, roundOverride.value?.stats ?? null),
);
const roundHp = computed(() => props.blood ?? scaled.value?.hp ?? shownLevel.value.maxHp);
const roundAtk = computed(() => scaled.value?.atk ?? shownLevel.value.atk);

/** 每级数值表：与 PRTS 的表格行一一对应，窄卡排成 3 列 × 4 行。
 *  `ov` = 这一格的白值被关卡 / 模式覆盖过（回合页才可能为真） */
const statRows = computed<{ label: string; value: string; ov?: boolean }[]>(() => {
  const lv = shownLevel.value;
  const inRound = isRound.value;
  const over = roundOverride.value?.stats ?? null;
  const has = (k: "hp" | "atk" | "def" | "res") => over?.[k] !== undefined;
  return [
    { label: "最大生命值", value: inRound ? String(roundHp.value) : fmtEnemyNumber(lv.maxHp), ov: inRound && has("hp") },
    { label: "攻击力", value: inRound ? String(roundAtk.value) : fmtEnemyNumber(lv.atk), ov: inRound && has("atk") },
    { label: "防御力", value: inRound ? String(scaled.value?.def ?? lv.def) : fmtEnemyNumber(lv.def), ov: inRound && has("def") },
    {
      label: "法术抗性",
      value: intText(inRound ? scaled.value?.res ?? lv.magicResistance : lv.magicResistance),
      ov: inRound && has("res"),
    },
    { label: "攻击半径", value: orDash(lv.rangeRadius) },
    { label: "重量", value: intText(lv.massLevel) },
    { label: "移动速度", value: intText(lv.moveSpeed) },
    { label: "攻击间隔", value: intText(lv.baseAttackTime) },
    { label: "元素抗性", value: intText(lv.epResistance) },
    { label: "损伤抵抗", value: intText(lv.epDamageResistance) },
    { label: "基础嘲讽等级", value: intText(lv.tauntLevel) },
    { label: "目标价值", value: intText(lv.lifePointReduce) },
  ];
});

const talents = computed(() => shownLevel.value.talents ?? []);
const skills = computed(() => shownLevel.value.skills ?? []);
const toJson = (v: unknown): string => JSON.stringify(v);

/**
 * 卫戍数据那四格的生命按**万**缩写（四列并排，写全 `6,555,000` 排不下；
 * 详情页别处仍用逗号全量，这里只是列宽所限）。
 */
function hpWan(v: number | null): string {
  if (v == null) return "—";
  if (Math.abs(v) < 10_000) return String(v);
  const w = v / 10_000;
  return `${String(Number(w.toFixed(w < 100 ? 1 : 0)))}万`;
}

/** 「卫戍数据」：只要各难度模式的生命（ADR-0121），本局那一档高亮 */
const garrisonTiers = computed(() => props.garrison?.tiers ?? []);

</script>

<template>
  <div class="sheet">
    <!-- 顶部信息框（级别 0 口径） -->
    <div class="top-box">
      <div class="top-row">
        <span class="pair"><span class="k">种类</span><span class="v">{{ topRace }}</span></span>
        <span class="pair"><span class="k">地位级别</span><span class="v">{{ labelOf(LEVEL_TYPE_LABEL, enemy.levelType) }}</span></span>
        <span class="pair"><span class="k">攻击性</span><span class="v">{{ topAttack }}</span></span>
        <span class="pair"><span class="k">行动方式</span><span class="v">{{ topMotion }}</span></span>
      </div>
      <div v-if="enemy.desc" class="top-desc">
        <RichText :text="enemy.desc" :data="constants" />
      </div>
    </div>

    <!-- 卫戍数据（ADR-0121）：只要各难度模式的生命表值；本局那一档高亮 -->
    <div v-if="garrisonTiers.length" class="block">
      <p class="sheet-h">卫戍数据</p>
      <div class="gd-rows">
        <span
          v-for="t in garrisonTiers"
          :key="t.modeId"
          class="gd-cell"
          :class="{ on: t.modeId === garrison?.modeId }"
          :title="t.modeId === garrison?.modeId ? '本局难度' : ''"
        >
          <span class="gd-k">{{ t.tier }}</span>
          <b class="gd-v">{{ hpWan(t.hp) }}</b>
        </span>
      </div>
    </div>

    <!-- 能力 -->
    <div v-if="abilities.length" class="block">
      <p class="sheet-h">能力</p>
      <ul class="ability-list">
        <li v-for="(a, i) in abilities" :key="i" :class="{ caption: a.format === 'TITLE' }">
          <span v-if="a.marker" class="mk" :class="`mk-${a.marker}`" aria-hidden="true">{{ a.marker === "dot" ? "•" : "×" }}</span>
          <RichText :text="a.text" :data="constants" />
        </li>
      </ul>
    </div>

    <!-- 级别页签 + 该级别的完整数据 -->
    <div class="block">
      <div class="level-head">
        <p class="sheet-h">级别</p>
        <div v-if="enemy.levels.length > 1 || showRound" class="level-tabs">
          <button
            v-for="(lv, i) in enemy.levels"
            :key="lv.level"
            :class="{ on: !isRound && i === levelIndex }"
            @click="levelIndex = i"
          >
            级别 {{ lv.level }}
          </button>
          <!-- 当前回合加成后的数据：从当回合敌人 / 首领卡进来才有 -->
          <button v-if="showRound" :class="{ on: isRound }" @click="levelIndex = enemy.levels.length">
            回合 {{ round }}
          </button>
        </div>
        <span v-else class="lv-only">级别 0</span>
        <!-- 白值被关卡 / 模式覆盖过（ADR-0205）：这一页的数是「覆盖值 × 回合倍率」 -->
        <span
          v-if="isRound && roundOverride"
          class="ov-badge"
          :title="overrideTipText(roundOverride)"
        >{{ OVERRIDE_BADGE }}</span>
      </div>

      <div class="level-table">
        <div v-if="shownLevel.desc" class="level-desc">
          <RichText :text="shownLevel.desc" :data="constants" />
        </div>
        <div class="stat-grid">
          <div
            v-for="cell in statRows"
            :key="cell.label"
            class="stat"
            :title="cell.ov && roundOverride ? overrideTipText(roundOverride) : ''"
          >
            <span>{{ cell.label }}<em v-if="cell.ov" class="ov-star" aria-hidden="true">*</em></span>
            <b>{{ cell.value }}</b>
          </div>
        </div>
        <!-- `*` 的含义写在这里：哪一格、哪个值、哪一层覆盖（模式 / 具体关卡） -->
        <p v-if="isRound && roundOverride" class="ov-note">
          * 取覆盖值：{{ overrideCellsText(roundOverride) }}（{{ overrideSourceText(roundOverride) }}）
        </p>
        <div class="level-line">
          <span class="k">异常抗性</span>
          <span v-if="immunities.length" class="immunities">
            <span v-for="name in immunities" :key="name" class="imm">{{ name }}</span>
          </span>
          <span v-else class="v dim">无</span>
        </div>
      </div>

      <!-- 天赋 / 技能：enemy_database 原始机器参数，原样展示；默认折叠（HUD 卡窄，先让人看四维） -->
      <div v-if="talents.length || skills.length" class="mech">
        <details v-if="talents.length" :key="`t-${enemy.id}-${shownLevel.level}`" class="mech-fold">
          <summary class="sheet-h">天赋 <span class="fold-n">{{ talents.length }}</span></summary>
          <ul class="raw-list">
            <li v-for="(t, i) in talents" :key="'t' + i"><code>{{ toJson(t) }}</code></li>
          </ul>
        </details>
        <details v-if="skills.length" :key="`s-${enemy.id}-${shownLevel.level}`" class="mech-fold">
          <summary class="sheet-h">技能 <span class="fold-n">{{ skills.length }}</span></summary>
          <ul class="raw-list">
            <li v-for="(s, i) in skills" :key="'s' + i"><code>{{ toJson(s) }}</code></li>
          </ul>
        </details>
      </div>
    </div>

    <!-- 相关敌人（游戏 linkEnemies；不在图鉴里的不可点） -->
    <div v-if="enemy.linkEnemies.length" class="block">
      <p class="sheet-h">相关敌人</p>
      <div class="links">
        <template v-for="link in enemy.linkEnemies" :key="link.id">
          <button v-if="link.inHandbook" class="link" @click="emit('select', link.id)">
            {{ cleanEnemyName(link.name) }}
          </button>
          <span v-else class="link off">{{ cleanEnemyName(link.name) }}</span>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.sheet {
  display: flex;
  flex-direction: column;
  gap: 8px;
  font-size: 10.5px;
  line-height: 1.5;
}
.pair {
  display: inline-flex;
  gap: 3px;
  align-items: baseline;
  min-width: 0;
}
.k {
  color: var(--ak-dim-2);
  white-space: nowrap;
}
.v {
  color: var(--ak-text);
  min-width: 0;
  word-break: break-word;
}
.dim {
  color: var(--ak-dim);
}
.top-box {
  border: 1px solid var(--ak-line);
  background: rgba(255, 255, 255, 0.02);
  padding: 6px 7px;
}
.top-row {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 10px;
}
.top-desc {
  margin-top: 5px;
  padding-top: 5px;
  border-top: 1px solid var(--ak-line);
  color: var(--ak-dim);
}
.block {
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.sheet-h {
  margin: 0;
  color: var(--ak-gold);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
}
/* 卫戍数据（ADR-0121）：两列键值，与下面的四维表分开一块 */
.gd-rows {
  /* 四档难度排一行（用户 2026-12-07：「生命只有四档，一行就够了」） */
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 3px 6px;
}
.gd-cell {
  display: flex;
  align-items: baseline;
  gap: 4px;
  min-width: 0;
  font-size: 10.5px;
  color: var(--ak-text);
  font-variant-numeric: tabular-nums;
}
.gd-k {
  color: var(--ak-dim-2);
  white-space: nowrap;
}
/* 本局难度那一格描一道金，和「图鉴原值」区分开 */
.gd-cell.on .gd-v {
  color: var(--ak-gold-hi);
}
.gd-v {
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ability-list {
  margin: 0;
  padding: 0;
  list-style: none;
  color: var(--ak-text);
}
.ability-list li {
  padding-left: 12px;
  position: relative;
}
.ability-list li + li {
  margin-top: 2px;
}
.ability-list .mk {
  position: absolute;
  left: 0;
  top: 0;
  width: 10px;
  color: var(--ak-dim);
  text-align: center;
}
.ability-list .mk-silence {
  color: var(--ak-gold);
}
.ability-list li.caption {
  padding: 2px 6px;
  background: rgba(242, 182, 46, 0.14);
  color: var(--ak-gold-hi);
  font-weight: 600;
}
.level-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.level-tabs {
  display: flex;
  gap: 4px;
}
.level-tabs button,
.link {
  border: 1px solid var(--ak-line);
  background: transparent;
  color: var(--ak-text);
  font: inherit;
  padding: 1px 7px;
  cursor: pointer;
}
.level-tabs button:hover,
.link:hover {
  border-color: var(--ak-gold);
  color: var(--ak-gold);
}
.level-tabs button.on {
  border-color: var(--ak-gold);
  background: rgba(242, 182, 46, 0.14);
  color: var(--ak-gold-hi);
}
.lv-only {
  color: var(--ak-dim);
  font-size: 10px;
}
/* 关卡 / 模式覆盖（ADR-0205）：页签行右端一枚金框小标 + 四维格子上的 `*` + 表下一行说明 */
.ov-badge {
  padding: 0 4px;
  border: 1px solid rgba(242, 182, 46, 0.55);
  color: var(--ak-gold);
  font-size: 9px;
  line-height: 1.5;
  white-space: nowrap;
}
.ov-star {
  color: var(--ak-gold);
  font-style: normal;
  margin-left: 1px;
}
.ov-note {
  margin: 0;
  padding: 3px 7px;
  border-top: 1px solid var(--ak-line);
  background: rgba(242, 182, 46, 0.08);
  color: var(--ak-gold-hi);
  font-size: 9.5px;
}
.level-table {
  border: 1px solid var(--ak-line);
}
.level-line {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 9px;
  padding: 5px 7px;
  background: rgba(255, 255, 255, 0.02);
}
.level-desc {
  padding: 5px 7px;
  border-top: 1px solid var(--ak-line);
  color: var(--ak-dim);
}
.stat-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 1px;
  background: var(--ak-line);
  border-top: 1px solid var(--ak-line);
}
.stat {
  background: rgba(12, 13, 16, 0.98);
  padding: 4px 5px;
  text-align: center;
}
.stat span {
  display: block;
  font-size: 9px;
  color: var(--ak-dim-2);
  white-space: nowrap;
}
.stat b {
  color: var(--ak-gold-hi);
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.immunities {
  display: flex;
  flex-wrap: wrap;
  gap: 3px 8px;
}
.imm {
  color: var(--ak-gold-hi);
}
.mech {
  display: flex;
  flex-direction: column;
  gap: 5px;
}
/* 天赋 / 技能默认折叠：标题行就是 summary，点一下展开 */
.mech-fold > summary {
  display: flex;
  align-items: center;
  gap: 5px;
  list-style: none;
  cursor: pointer;
}
.mech-fold > summary::-webkit-details-marker {
  display: none;
}
.mech-fold > summary::before {
  content: "▸";
  color: var(--ak-dim);
  font-size: 9px;
  transition: transform 0.12s;
}
.mech-fold[open] > summary::before {
  transform: rotate(90deg);
}
.fold-n {
  color: var(--ak-dim-2);
  font-size: 9px;
  font-weight: 400;
  letter-spacing: 0;
}
.mech-fold .raw-list {
  margin-top: 4px;
}
.raw-list {
  margin: 0;
  padding: 0;
  list-style: none;
  border: 1px solid var(--ak-line);
  background: rgba(8, 9, 11, 0.86);
}
.raw-list li + li {
  border-top: 1px solid var(--ak-line);
}
.raw-list code {
  display: block;
  max-height: 110px;
  overflow: auto;
  padding: 4px 6px;
  font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
  font-size: 9.5px;
  line-height: 1.45;
  color: var(--ak-text);
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}
.links {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}
.link {
  padding: 1px 8px;
  border-radius: 0;
}
.link.off {
  border-style: dashed;
  color: var(--ak-dim-2);
  cursor: default;
}
span.link:hover {
  border-color: var(--ak-line);
  color: var(--ak-dim-2);
}
</style>
