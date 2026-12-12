<script setup lang="ts">
/**
 * 棋子图鉴（用户 2026-12-05，ADR-0089）—— 参考 arknights_actool 的「棋子」页（`ChessTab.vue`），
 * 在 360 宽的看板里做成一格一干员、点开看这一枚棋子的数据。
 *
 * 只列**干员棋子**（`charChesses` 里带 `charId` 的）：自选（DIY）棋子没有干员 / 头像，装置 /
 * 法术棋子没有干员面板，两者都不在格子里（口径同 actool 的棋子页）。
 *
 * 详情 = 等阶 / 态 / 练度 + 盟约 + 卫戍特质 + **基础面板 / 技能 / 特性 / 天赋**（后四项来自
 * `operator_stats` / `skills` / `modules`，第一次点开时才读）。
 */
import { computed, ref, watch } from "vue";
import { dataApi } from "@kit/data";
import type {
  CharChess,
  ChessesFile,
  GarrisonsFile,
  ModulesFile,
  OperatorStatsFile,
  SkillsFile,
} from "@kit/dataTypes";
import type { RichTextData } from "../types";
import RichText from "@kit/components/RichText.vue";
import { BONUS_TIERS, bonusTierOf, filterChessRows, groupChess, parseGarrisonDesc, stateText, statusText, tierText, type ChessCharRow } from "../chessDex";
import {
  attackIntervalSeconds,
  clampSkillLevelIndex,
  clampSpec,
  computePanel,
  effectiveTalents,
  effectiveTrait,
  isPassiveSkill,
  phaseIndexOf,
  roundHalfEven,
  skillChargeLabel,
  skillDurationLabel,
  skillLevelLabel,
  skillTriggerLabel,
  type BuildSpec,
} from "../operatorStats";

const props = defineProps<{
  chesses: ChessesFile | null;
  garrisons: GarrisonsFile | null;
  constants: RichTextData | null;
  /** 浮窗里（独立成窗）默认铺开网格；记录板里先只画筛选行，点等阶再展开（记录板高度有限） */
  standalone?: boolean;
  /**
   * 外壳模式（信息窗，ADR-0092）：筛选（等阶 / 盟约）与视图都由外壳的工具栏与筛选条持有，
   * 组件里那一行不画；网格 / 列表由 `view` 决定，详情改成整页（不再是压在列表上的小卡）。
   */
  shell?: boolean;
  /** 网格还是列表（外壳切换） */
  view?: "grid" | "list";
  /** 等阶筛选（外壳持有，0 = 全部） */
  tier?: number;
  /** 核心盟约筛选（外壳持有；空 = 不设条件，组内多选并集） */
  cores?: string[];
  /** 附加盟约筛选（外壳持有；空 = 不设条件，组内多选并集） */
  adds?: string[];
  /** 「无核心」那枚 chip（没有阵营盟约的干员） */
  noCore?: boolean;
  /** 每个干员的额外加成档位（`config.chessBonus`；缺省 = 3 精二60级） */
  bonusMap?: Record<string, number> | null;
}>();

const emit = defineEmits<{ "bonus-change": [charId: string, tier: number] }>();

/** 0 = 全部；1~6 = 该等阶 */
const tierFilter = ref(0);
/** 网格展不展开：浮窗直接展开；记录板里点一下等阶 / 全部才展开 */
const expanded = ref(Boolean(props.standalone));
watch(
  () => props.standalone,
  (v) => {
    if (v) expanded.value = true;
  },
);
const sel = ref<ChessCharRow | null>(null);
const tier = ref(0);
const state = ref<"initial" | "elite">("initial");
const failed = ref<Set<string>>(new Set());
/** 技能图标加载失败（按 iconId 记；失败时退成技能名首字） */
const skillFailed = ref<Set<string>>(new Set());
/** 当前选中的技能下标 */
const skillIdx = ref(0);

const rows = computed(() => groupChess(props.chesses?.charChesses ?? []));
/** 外壳模式下等阶 / 盟约筛选由外壳持有（ADR-0092）；组件自己那套只在非外壳模式用 */
const activeTier = computed(() => (props.shell ? props.tier ?? 0 : tierFilter.value));
const filtered = computed(() =>
  filterChessRows(rows.value, {
    tier: activeTier.value,
    cores: props.shell ? props.cores ?? [] : [],
    adds: props.shell ? props.adds ?? [] : [],
    noCore: props.shell ? Boolean(props.noCore) : false,
  }),
);
/** 空态：外壳模式下筛掉了就是「没有符合的干员」，没读到数据才说数据；
 *  组内是交集，所以同时挂着两条以上条件时把「同时」写出来，免得以为筛选坏了 */
const emptyText = computed(() => {
  if (!rows.value.length) return "还没读到棋子数据";
  if (!props.shell) return tierFilter.value ? "这一档没有棋子" : "没有符合的干员";
  const conds =
    (props.cores?.length ?? 0) + (props.adds?.length ?? 0) + (props.noCore ? 1 : 0) + (activeTier.value ? 1 : 0);
  return conds > 1 ? "没有同时符合的干员" : "没有符合的干员";
});
/** 列表视图里每一行的盟约名（取这一名干员第一枚棋子的 `bondNames`） */
function rowBonds(row: ChessCharRow): string[] {
  return row.pieces[0]?.bondNames ?? [];
}

const garrisonMap = computed(
  () => new Map((props.garrisons?.garrisons ?? []).map((g) => [g.garrisonId, g] as const)),
);

const piece = computed<CharChess | null>(() => {
  const row = sel.value;
  if (!row) return null;
  const wantTier = tier.value || row.tiers[0];
  const wantGolden = state.value === "elite";
  return (
    row.pieces.find((p) => p.tier === wantTier && p.isGolden === wantGolden) ??
    row.pieces.find((p) => p.tier === wantTier) ??
    row.pieces[0] ??
    null
  );
});

/**
 * 额外加成档位：**每个干员独立**，存在 `config.chessBonus[charId]`（父组件负责落盘 + 广播）。
 * 没有记录过的干员默认 3（精二60级）。
 */
const bonusTier = computed(() => {
  const id = piece.value?.charId;
  const v = id ? props.bonusMap?.[id] : undefined;
  return typeof v === "number" ? v : 3;
});

function pickBonus(tier: number) {
  const id = piece.value?.charId;
  if (id) emit("bonus-change", id, tier);
}

/** 详情里那几条卫戍特质（触发时机从正文开头剥出来） */
const garrisonViews = computed(() => {
  const p = piece.value;
  if (!p) return [];
  return p.garrisonIds
    .map((id) => garrisonMap.value.get(id))
    .filter((g): g is NonNullable<typeof g> => Boolean(g))
    .map((g) => ({ ...parseGarrisonDesc(g.garrisonDesc), desc: g.garrisonDesc, event: g.eventTypeDesc }));
});

// ── 干员本体（基础面板 / 技能 / 特性 / 天赋）：第一次点开详情时才读，约 7 MB ──────
const opStats = ref<OperatorStatsFile | null>(null);
const opSkills = ref<SkillsFile | null>(null);
const opModules = ref<ModulesFile | null>(null);
const opLoading = ref(false);
const opError = ref("");

async function ensureOperatorData() {
  if (opStats.value || opLoading.value) return;
  opLoading.value = true;
  opError.value = "";
  try {
    const [stats, skills, modules] = await Promise.all([
      dataApi.operatorStats(),
      dataApi.skills(),
      dataApi.modules(),
    ]);
    opStats.value = stats;
    opSkills.value = skills;
    opModules.value = modules;
  } catch {
    opError.value = "没有读到干员数据";
  } finally {
    opLoading.value = false;
  }
}

const operator = computed(() => {
  const p = piece.value;
  return p?.charId ? opStats.value?.operators?.[p.charId] ?? null : null;
});

const modulesMap = computed(() => opModules.value?.modules ?? {});

/** 该干员可选的模组（类型），名称来自 `modules.json`；证章本身就是「无模组」，不另设「无」项 */
const moduleOptions = computed(() => {
  const st = operator.value;
  if (!st) return [];
  return (st.moduleIds ?? [])
    .map((id) => modulesMap.value[id])
    .filter((m): m is NonNullable<typeof m> => Boolean(m))
    .map((m) => ({ id: m.id, name: m.name }));
});

/**
 * 棋子默认模组（类型）：`defaultUniEquipId` 必须在该干员的模组列表里（actool `chessModuleId`
 * 同一口径）；拿不到就退到列表第一个。精锐态才显示这个下拉。
 */
const moduleIdSel = ref("");
const showModule = computed(() => Boolean(piece.value?.isGolden && moduleOptions.value.length > 0));

/**
 * 模组等级在卫戍里是**固定的**（棋子自己的 `status.equipLevel`），这里不提供选择；
 * 换模组类型时只按新模组的 `phases` 数夹一下（证章类没有等级）。
 */
const moduleLevel = computed(() => {
  const p = piece.value;
  const mod = moduleIdSel.value ? modulesMap.value[moduleIdSel.value] ?? null : null;
  if (!p?.isGolden || !mod) return 0;
  return Math.min(Math.max(p.status.equipLevel ?? 0, 0), mod.phases.length);
});

const moduleDetail = computed(() => (moduleIdSel.value ? modulesMap.value[moduleIdSel.value] ?? null : null));

// 换棋子 / 数据刚读到时：回到这枚棋子自带的模组（拿不到就用列表第一个）
watch([piece, operator], () => {
  const p = piece.value;
  const st = operator.value;
  const id = p?.defaultUniEquipId;
  const ids = st?.moduleIds ?? [];
  moduleIdSel.value = p?.isGolden && ids.length ? (id && ids.includes(id) ? id : ids[0]) : "";
});

/**
 * 这枚棋子的练度：精英化 / 等级 / 信赖 / 模组都取棋子数据；潜能用 1（HUD 不知道博士的 box，
 * actool 的棋子页用的是面板侧录入的潜能）。模组类型可被「模组」下拉改（等级固定）。
 */
const spec = computed<BuildSpec | null>(() => {
  const st = operator.value;
  const p = piece.value;
  if (!st || !p) return null;
  return clampSpec(st, {
    phase: phaseIndexOf(p.status.evolvePhase),
    level: p.status.charLevel,
    trust: p.status.favorPoint ?? 0,
    potential: 1,
    moduleId: moduleIdSel.value || null,
    moduleLevel: moduleLevel.value,
  });
});

const panel = computed(() =>
  operator.value && spec.value ? computePanel(operator.value, modulesMap.value, spec.value) : null,
);

const panelCells = computed(() => {
  const t = panel.value?.total;
  if (!t) return [];
  const b = bonusTierOf(bonusTier.value);
  const add = (v: number, pct: number) => (pct ? roundHalfEven(v * (1 + pct / 100)) : v);
  return [
    { label: "生命上限", value: String(add(t.maxHp, b.hp)) },
    { label: "攻击力", value: String(add(t.atk, b.atk)) },
    { label: "防御力", value: String(add(t.def, b.def)) },
    { label: "法术抗性", value: String(t.magicResistance) },
    { label: "部署费用", value: String(t.cost) },
    { label: "阻挡数", value: String(t.blockCnt) },
    { label: "攻击间隔", value: attackIntervalSeconds(t).toFixed(2) },
    { label: "再部署", value: String(t.respawnTime) },
  ];
});

const traitText = computed(() => {
  const t = operator.value && spec.value ? effectiveTrait(operator.value, modulesMap.value, spec.value) : null;
  if (!t) return "";
  return [t.text, ...t.additions].filter(Boolean).join("\n");
});

const talentRows = computed(() => {
  if (!operator.value || !spec.value) return [];
  return effectiveTalents(operator.value, modulesMap.value, spec.value)
    .filter((r) => !r.locked && r.name)
    .map((r) => ({ name: r.name, desc: r.description, changed: r.changed, added: r.added }));
});

/** 三个技能都列；棋子默认带的那一个默认选中 */
const skillRows = computed(() => {
  const st = operator.value;
  const p = piece.value;
  const sk = opSkills.value;
  if (!st || !p || !sk) return [];
  return (st.skillIds ?? [])
    .map((id, i) => {
      const skill = sk.skills[id];
      if (!skill) return null;
      const idx = clampSkillLevelIndex(skill, p.status.skillLevel - 1);
      const lv = skill.levels[idx] ?? null;
      return {
        id,
        iconId: skill.iconId || id,
        name: skill.name,
        idx,
        level: skillLevelLabel(idx),
        desc: lv?.description ?? "",
        lv,
        passive: isPassiveSkill(lv?.skillType),
        isDefault: i === (p.defaultSkillIndex ?? 0),
      };
    })
    .filter((s): s is NonNullable<typeof s> => Boolean(s));
});

const currentSkill = computed(() => {
  const list = skillRows.value;
  if (!list.length) return null;
  return list[Math.min(Math.max(skillIdx.value, 0), list.length - 1)];
});

/** 标签：被动只写「被动」；主动写回复 / 触发 + 持续时间（有才写） */
const skillTags = computed(() => {
  const s = currentSkill.value;
  if (!s) return [];
  const out = s.passive ? ["被动"] : [skillChargeLabel(s.lv?.spType), skillTriggerLabel(s.lv?.skillType)];
  const duration = skillDurationLabel(s.lv);
  if (duration) out.push(duration);
  return out.filter((t) => t && t !== "—");
});

// 换棋子 / 换态 / 换阶时回到这枚棋子的默认技能
watch(piece, (p) => {
  if (p) skillIdx.value = p.defaultSkillIndex ?? 0;
});

function onSkillError(iconId: string) {
  const next = new Set(skillFailed.value);
  next.add(iconId);
  skillFailed.value = next;
}

function open(row: ChessCharRow, event: MouseEvent) {
  event.stopPropagation();
  sel.value = row;
  tier.value = row.tiers[0];
  state.value = row.pieces.some((p) => !p.isGolden) ? "initial" : "elite";
  void ensureOperatorData();
}

/** 点等阶（或「全部」）= 展开网格；再点同一档 = 回全部 */
function pickTier(t: number) {
  tierFilter.value = t;
  expanded.value = true;
}

function onImgError(charId: string) {
  const next = new Set(failed.value);
  next.add(charId);
  failed.value = next;
}

/** 这枚棋子有对应态的棋子吗（切换按钮只在有货时给） */
function hasState(row: ChessCharRow, t: number, golden: boolean): boolean {
  return row.pieces.some((p) => p.tier === t && p.isGolden === golden);
}

// 切到另一个等阶时，如果当前态在这个等阶没有棋子（8 名干员的两个等阶各有初始 / 精锐，
// 但数据不保证齐），退到该等阶实际有的那个态，别停在一个空的组合上。
watch(tier, (t) => {
  const row = sel.value;
  if (!row) return;
  if (!hasState(row, t, state.value === "elite")) {
    state.value = hasState(row, t, false) ? "initial" : "elite";
  }
});
</script>

<template>
  <div class="chess-dex" :class="{ shell }">
    <div v-if="!shell" class="filter-row">
      <button class="tier-filter" :class="{ on: tierFilter === 0 }" @click="pickTier(0)">全部</button>
      <button
        v-for="t in 6"
        :key="t"
        class="tier-filter"
        :class="{ on: tierFilter === t }"
        @click="pickTier(tierFilter === t ? 0 : t)"
      >
        {{ tierText(t) }}
      </button>
      <span class="grow" />
      <span class="count">{{ filtered.length }} 名</span>
    </div>

    <!-- 列表视图（ADR-0092）：一行一名干员，比网格更适合扫名字 / 查盟约 -->
    <div v-if="shell && view === 'list' && filtered.length" class="row-list">
      <button v-for="row in filtered" :key="row.charId" class="row-item" @click="open(row, $event)">
        <img
          v-if="!failed.has(row.charId)"
          class="ri-face"
          :src="`/avatar/${row.charId}.png`"
          alt=""
          loading="lazy"
          @error="onImgError(row.charId)"
        />
        <span v-else class="ri-face letter">{{ row.charName.slice(0, 2) }}</span>
        <span class="ri-main">
          <span class="ri-name">{{ row.charName }}</span>
          <span class="ri-meta">
            {{ row.tiers.map(tierText).join(" · ") }} 阶
            <template v-if="rowBonds(row).length"> · {{ rowBonds(row).slice(0, 3).join(" / ") }}</template>
          </span>
        </span>
        <span class="ri-end">
          <span v-if="row.pieces.every((p) => p.isHidden)" class="ri-tag">非售</span>
          <span class="ri-chev">›</span>
        </span>
      </button>
    </div>

    <div v-else-if="expanded && filtered.length" class="chess-grid">
      <button
        v-for="row in filtered"
        :key="row.charId"
        class="chess-tile"
        :class="{ off: row.pieces.every((p) => p.isHidden) }"
        :title="`${row.charName} · ${row.tiers.map(tierText).join(' / ')}`"
        @click="open(row, $event)"
      >
        <img
          v-if="!failed.has(row.charId)"
          class="face"
          :src="`/avatar/${row.charId}.png`"
          alt=""
          loading="lazy"
          @error="onImgError(row.charId)"
        />
        <span v-else class="face letter">{{ row.charName.slice(0, 2) }}</span>
        <span class="name">{{ row.charName }}</span>
        <span class="tier badge">{{ row.tiers.map(tierText).join("·") }}</span>
        <span v-if="row.pieces.every((p) => p.isHidden)" class="off-tag">非售</span>
      </button>
    </div>
    <p v-else-if="expanded" class="empty">{{ emptyText }}</p>

    <!-- 棋子详情 -->
    <div v-if="sel && piece" class="cd-mask" :class="{ sheet: shell }" @click.self="sel = null">
      <div class="cd-card">
        <header class="cd-head">
          <img
            v-if="!failed.has(sel.charId)"
            class="cd-face"
            :src="`/avatar/${sel.charId}.png`"
            alt=""
            @error="onImgError(sel.charId)"
          />
          <span v-else class="cd-face letter">{{ sel.charName.slice(0, 2) }}</span>
          <div class="cd-title">
            <strong>{{ sel.charName }}</strong>
            <span class="cd-sub">{{ tierText(piece.tier) }} · {{ stateText(piece.isGolden) }}</span>
          </div>
          <button class="chip-btn" @click="sel = null">{{ shell ? "‹ 棋子图鉴" : "✕" }}</button>
        </header>

        <div v-if="sel.tiers.length > 1" class="sw-row">
          <span class="sw-k">等阶</span>
          <button
            v-for="t in sel.tiers"
            :key="t"
            class="sw-btn"
            :class="{ on: tier === t }"
            @click="tier = t"
          >
            {{ tierText(t) }}
          </button>
        </div>
        <div class="sw-row">
          <span class="sw-k">态</span>
          <button
            v-if="hasState(sel, tier, false)"
            class="sw-btn"
            :class="{ on: !piece.isGolden }"
            @click="state = 'initial'"
          >
            初始
          </button>
          <button
            v-if="hasState(sel, tier, true)"
            class="sw-btn"
            :class="{ on: piece.isGolden }"
            @click="state = 'elite'"
          >
            精锐
          </button>
          <span class="sw-note">{{ statusText(piece.status) }}</span>
        </div>

        <div v-if="piece.bondNames.length" class="bonds">
          <span class="k">盟约</span>
          <span v-for="(b, i) in piece.bondNames" :key="piece.bondIds[i] ?? b" class="bond">{{ b }}</span>
        </div>

        <div v-if="garrisonViews.length" class="garrisons">
          <p class="block-h">卫戍特质</p>
          <div v-for="(g, i) in garrisonViews" :key="i" class="garrison">
            <div class="g-head">
              <span class="g-event">{{ g.event }}</span>
              <span v-for="(tr, ti) in g.triggers" :key="ti" class="g-trigger">{{ tr }}</span>
            </div>
            <p class="g-body"><RichText :text="g.body" :data="constants" /></p>
          </div>
        </div>

        <!-- 干员本体：基础面板 / 技能 / 特性 / 天赋（数据第一次点开时才读） -->
        <div v-if="opLoading" class="op-note">正在读干员数据…</div>
        <div v-else-if="opError" class="op-note">{{ opError }}</div>
        <template v-else-if="operator">
          <div class="op-block">
            <div class="panel-head">
              <p class="block-h">基础面板</p>
              <div class="panel-opts">
                <label v-if="showModule" class="opt" :title="moduleDetail?.name ?? '无模组'">
                  <span class="opt-k">模组</span>
                  <select
                    class="sel wide"
                    :value="moduleIdSel"
                    @change="moduleIdSel = ($event.target as HTMLSelectElement).value"
                  >
                    <option v-for="m in moduleOptions" :key="m.id" :value="m.id">
                      {{ m.name }}
                    </option>
                  </select>
                </label>
                <label class="opt">
                  <span class="opt-k">养成</span>
                  <select
                    class="sel"
                    :value="bonusTier"
                    @change="pickBonus(Number(($event.target as HTMLSelectElement).value))"
                  >
                    <option v-for="b in BONUS_TIERS" :key="b.tier" :value="b.tier">{{ b.label }}</option>
                  </select>
                </label>
              </div>
            </div>
            <div class="panel-grid">
              <div v-for="c in panelCells" :key="c.label" class="pcell">
                <span>{{ c.label }}</span><b>{{ c.value }}</b>
              </div>
            </div>
          </div>

          <div v-if="skillRows.length" class="op-block">
            <p class="block-h">技能</p>
            <div class="skill-rail">
              <button
                v-for="(s, i) in skillRows"
                :key="s.id"
                class="skill-tile"
                :class="{ on: i === skillIdx }"
                :title="s.name"
                @click="skillIdx = i"
              >
                <img
                  v-if="!skillFailed.has(s.iconId)"
                  class="skill-img"
                  :src="`/skill/${s.iconId}.png`"
                  alt=""
                  @error="onSkillError(s.iconId)"
                />
                <span v-else class="skill-img placeholder">{{ s.name.slice(0, 1) }}</span>
                <span v-if="!s.passive && s.lv" class="sp-badges">
                  <span class="sp-badge" title="初始技力">
                    <img class="sp-glyph" :src="'/ui/operator/sp-start.png'" alt="" />
                    <span>{{ s.lv.initSp ?? 0 }}</span>
                  </span>
                  <span class="sp-badge" title="技力需求">
                    <img class="sp-glyph" :src="'/ui/operator/sp-cost.png'" alt="" />
                    <span>{{ s.lv.spCost ?? 0 }}</span>
                  </span>
                </span>
              </button>
              <div class="skill-heading">
                <div class="skill-name">{{ currentSkill?.name ?? "—" }}</div>
                <div class="skill-sub">
                  <span class="level-chip">{{ currentSkill?.level }}</span>
                  <span class="dim small">技能 {{ skillIdx + 1 }} / {{ skillRows.length }}</span>
                </div>
              </div>
            </div>
            <div class="tag-row">
              <span v-for="t in skillTags" :key="t" class="tag-chip">{{ t }}</span>
            </div>
            <p v-if="currentSkill" class="fold-body"><RichText :text="currentSkill.desc" :data="constants" /></p>
          </div>

          <div v-if="traitText" class="op-block">
            <p class="block-h">特性</p>
            <p class="fold-body"><RichText :text="traitText" :data="constants" /></p>
          </div>

          <div v-if="talentRows.length" class="op-block">
            <p class="block-h">天赋</p>
            <div v-for="(t, i) in talentRows" :key="i" class="talent">
              <p class="talent-name">
                {{ t.name }}
                <span v-if="t.added" class="tag">追加</span>
                <span v-else-if="t.changed" class="tag">模组</span>
              </p>
              <p class="fold-body"><RichText :text="t.desc" :data="constants" /></p>
            </div>
          </div>
        </template>
        <p v-else class="op-note">没有这枚棋子的干员数据</p>
      </div>
    </div>
  </div>
</template>

<style scoped>
.chess-dex {
  display: flex;
  flex-direction: column;
  gap: 5px;
  font-size: 10px;
}
.filter-row {
  display: flex;
  align-items: center;
  gap: 3px;
  flex-wrap: wrap;
}
.tier-filter {
  background: transparent;
  border: 1px solid var(--ak-line);
  color: var(--ak-dim);
  font: inherit;
  padding: 1px 6px;
  cursor: pointer;
}
.tier-filter:hover {
  border-color: var(--ak-gold);
  color: var(--ak-gold);
}
.tier-filter.on {
  border-color: var(--ak-gold);
  background: rgba(242, 182, 46, 0.14);
  color: var(--ak-gold-hi);
}
.grow {
  flex: 1;
}
.count {
  color: var(--ak-dim-2);
  font-size: 9px;
}
.chess-grid {
  display: grid;
  grid-template-columns: repeat(6, minmax(0, 1fr));
  gap: 3px;
  /* 144 名全铺开会让记录板长到两屏；网格自己滚，记录板只多这一块（同记录块的做法） */
  max-height: 460px;
  overflow-y: auto;
  align-content: start;
}
.chess-tile {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 1px;
  padding: 2px 2px 3px;
  background: rgba(255, 255, 255, 0.02);
  border: 1px solid var(--ak-line);
  color: var(--ak-dim);
  font: inherit;
  cursor: pointer;
}
.chess-tile:hover {
  border-color: var(--ak-gold);
}
.chess-tile.off {
  border-style: dashed;
}
.face {
  width: 100%;
  aspect-ratio: 1;
  object-fit: cover;
  background: #0b0c0e;
}
.face.letter {
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 13px;
  color: var(--ak-dim-2);
}
.name {
  width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  text-align: center;
  font-size: 9px;
  line-height: 1.2;
}
.badge {
  position: absolute;
  right: 1px;
  bottom: 12px;
  padding: 0 2px;
  background: rgba(8, 9, 11, 0.86);
  color: var(--ak-gold-hi);
  font-size: 8px;
  font-variant-numeric: tabular-nums;
}
.off-tag {
  position: absolute;
  left: 1px;
  top: 1px;
  padding: 0 2px;
  background: rgba(8, 9, 11, 0.8);
  color: var(--ak-dim-2);
  font-size: 8px;
}
.empty {
  margin: 2px 0;
  color: var(--ak-dim);
}
/* 详情：压在看板上的小卡（和敌人详情同一个手势：金顶边、直角、✕ 关） */
.cd-mask {
  position: fixed;
  inset: 0;
  z-index: 12;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 10px;
  background: rgba(4, 5, 6, 0.8);
}
.cd-card {
  width: 100%;
  max-height: 100%;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 9px;
  background: linear-gradient(180deg, rgba(24, 25, 28, 0.98), rgba(9, 10, 12, 0.98));
  border: 1px solid var(--ak-line-2);
  border-top: 2px solid var(--ak-gold);
}
.cd-head {
  display: flex;
  align-items: center;
  gap: 7px;
}
.cd-face {
  width: 44px;
  height: 44px;
  flex: none;
  object-fit: cover;
  border: 1px solid var(--ak-line);
  background: #0b0c0e;
}
.cd-face.letter {
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 14px;
  color: var(--ak-dim-2);
}
.cd-title {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
.cd-title strong {
  font-size: 13px;
  font-weight: 700;
  letter-spacing: 0.06em;
}
.cd-sub {
  font-size: 9.5px;
  color: var(--ak-dim-2);
  word-break: break-all;
}
.chip-btn {
  flex: none;
  padding: 2px 7px;
  background: transparent;
  border: 1px solid var(--ak-line);
  color: var(--ak-dim);
  font: inherit;
  font-size: 11px;
  cursor: pointer;
}
.chip-btn:hover {
  border-color: var(--ak-gold);
  color: var(--ak-gold);
}
.sw-row {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.sw-k {
  color: var(--ak-dim-2);
  font-size: 9px;
}
.sw-btn {
  padding: 1px 8px;
  background: transparent;
  border: 1px solid var(--ak-line);
  color: var(--ak-text);
  font: inherit;
  cursor: pointer;
}
.sw-btn:hover {
  border-color: var(--ak-gold);
  color: var(--ak-gold);
}
.sw-btn.on {
  border-color: var(--ak-gold);
  background: rgba(242, 182, 46, 0.14);
  color: var(--ak-gold-hi);
}
.sw-note {
  color: var(--ak-dim);
  font-size: 9.5px;
}
.op-block {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding-top: 5px;
  border-top: 1px solid var(--ak-line);
}
.op-note {
  color: var(--ak-dim);
  font-size: 9.5px;
}
.panel-head {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.panel-opts {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
}
.opt {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}
.opt-k {
  color: var(--ak-dim-2);
  font-size: 9px;
  white-space: nowrap;
}
.sel {
  max-width: 78px;
  padding: 0 2px;
  border: 1px solid var(--ak-line);
  background: #0b0c0e;
  color: var(--ak-text);
  font: inherit;
  font-size: 9px;
  cursor: pointer;
}
.sel.wide {
  max-width: 132px;
}
.sel:hover {
  border-color: var(--ak-gold);
  color: var(--ak-gold);
}
.panel-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 1px;
  border: 1px solid var(--ak-line);
  background: var(--ak-line);
}
.pcell {
  padding: 4px 5px;
  text-align: center;
  background: rgba(12, 13, 16, 0.98);
}
.pcell span {
  display: block;
  font-size: 9px;
  color: var(--ak-dim-2);
  white-space: nowrap;
}
.pcell b {
  color: var(--ak-gold-hi);
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.skill-rail {
  display: flex;
  align-items: flex-end;
  gap: 4px;
}
.skill-tile {
  position: relative;
  width: 46px;
  height: 46px;
  flex: none;
  padding: 0;
  border: 1px solid var(--ak-line);
  background: #0b0c0e;
  cursor: pointer;
}
.skill-tile:hover,
.skill-tile.on {
  border-color: var(--ak-gold);
}
.skill-img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.skill-img.placeholder {
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--ak-dim-2);
  font-size: 16px;
}
.sp-badges {
  position: absolute;
  right: 0;
  bottom: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 1px;
  padding: 1px 2px;
  background: rgba(8, 9, 11, 0.78);
}
.sp-badge {
  display: flex;
  align-items: center;
  gap: 1px;
  color: var(--ak-text);
  font-size: 8px;
  line-height: 1;
}
.sp-glyph {
  width: 8px;
  height: 8px;
}
.skill-heading {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.skill-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--ak-text);
  font-size: 11px;
}
.skill-sub {
  display: flex;
  align-items: center;
  gap: 5px;
}
.level-chip {
  padding: 0 4px;
  border: 1px solid var(--ak-line-2);
  color: var(--ak-gold-hi);
  font-size: 9px;
}
.dim {
  color: var(--ak-dim);
}
.small {
  font-size: 9px;
}
.tag-row {
  display: flex;
  flex-wrap: wrap;
  gap: 3px;
}
.tag-chip {
  padding: 0 5px;
  border: 1px solid var(--ak-line);
  color: var(--ak-dim);
  font-size: 9px;
}
.fold-body {
  margin: 0;
  padding: 0 6px 4px;
  color: var(--ak-text);
  line-height: 1.5;
}
.talent + .talent {
  margin-top: 4px;
}
.talent-name {
  display: flex;
  align-items: baseline;
  gap: 4px;
  margin: 0 0 1px;
  color: var(--ak-gold-hi);
  font-weight: 600;
}
.tag {
  padding: 0 3px;
  border: 1px solid var(--ak-line);
  color: var(--ak-dim-2);
  font-size: 8px;
  font-weight: 400;
}
.k {
  color: var(--ak-dim-2);
  white-space: nowrap;
}
.bonds {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 3px 6px;
}
.bond {
  padding: 0 6px;
  border: 1px solid var(--ak-line);
  color: var(--ak-gold);
}
.block-h {
  margin: 0 0 3px;
  color: var(--ak-gold);
  font-weight: 600;
  letter-spacing: 0.06em;
}
.garrison + .garrison {
  margin-top: 5px;
}
.g-head {
  display: flex;
  flex-wrap: wrap;
  gap: 3px 6px;
  align-items: baseline;
}
.g-event {
  color: var(--ak-gold-hi);
  font-size: 9px;
}
.g-trigger {
  color: var(--ak-dim);
  font-size: 9px;
}
.g-trigger::before {
  content: "‹";
}
.g-trigger::after {
  content: "›";
}
.g-body {
  margin: 1px 0 0;
  color: var(--ak-text);
  line-height: 1.5;
}

/* ── 外壳模式（信息窗，ADR-0092）：筛选行交给外壳，详情整页铺开 ── */
.chess-dex.shell {
  padding: 0;
}
.row-list {
  display: flex;
  flex-direction: column;
  padding-top: 2px;
}
.row-item {
  display: grid;
  grid-template-columns: 32px 1fr auto;
  align-items: center;
  gap: 10px;
  height: 48px;
  padding: 0 4px;
  border: 0;
  border-bottom: 1px solid #1f232a;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.row-item:hover {
  background: #1e2228;
}
.ri-face {
  display: block;
  width: 32px;
  height: 32px;
  border-radius: 4px;
  object-fit: cover;
  background: #1f232a;
}
.ri-face.letter {
  display: grid;
  place-items: center;
  color: #a7aeb8;
  font-size: 11px;
}
.ri-main {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.ri-name {
  color: #e8eaee;
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ri-meta {
  color: #737a85;
  font-size: 11.5px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ri-end {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}
.ri-tag {
  padding: 1px 4px;
  border-radius: 3px;
  background: #272c33;
  color: #a7aeb8;
  font-size: 9.5px;
}
.ri-chev {
  color: #565c66;
  font-size: 11.5px;
}
/* 详情 = 整页（盖住列表，但底不透明，读起来像 push 了一页） */
.cd-mask.sheet {
  z-index: 50;
  padding: 0;
  align-items: stretch;
  justify-content: stretch;
  background: #16181c;
}
.cd-mask.sheet .cd-card {
  gap: 8px;
  padding: 12px 12px 20px;
  border: 0;
  border-radius: 0;
  background: transparent;
  max-height: none;
}
.cd-mask.sheet .chip-btn {
  border-color: #2a2f36;
  color: #a7aeb8;
}
/* 副标题跟敌人详情那页对齐（两边都是 11px，见 HudApp 的 `.hud.info .detail-sub`） */
.cd-mask.sheet .cd-sub {
  font-size: 11px;
}

/* ── 外壳模式的网格：和敌人图鉴同一套瓦片语言（方框 → 圆角瓦片、名字压在图上） ── */
.chess-dex.shell .chess-grid {
  grid-template-columns: repeat(auto-fill, minmax(96px, 1fr));
  gap: 12px 10px;
  max-height: none;
  overflow: visible;
}
.chess-dex.shell .chess-tile {
  display: block;
  aspect-ratio: 1 / 1;
  padding: 0;
  overflow: hidden;
  border-color: transparent;
  border-radius: 6px;
  background: #1f232a;
}
.chess-dex.shell .chess-tile:hover {
  border-color: #343b44;
}
.chess-dex.shell .face {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
.chess-dex.shell .name {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  padding: 16px 6px 5px;
  background: linear-gradient(to top, rgba(8, 10, 12, 0.9), rgba(8, 10, 12, 0.5) 55%, transparent);
  color: #fff;
  font-size: 11.5px;
  font-weight: 500;
  line-height: 1.5;
  text-align: center;
}
.chess-dex.shell .badge {
  top: 4px;
  right: 4px;
  bottom: auto;
  padding: 1px 4px;
  border-radius: 3px;
  background: rgba(10, 12, 15, 0.72);
  color: #cfd6df;
  font-size: 9.5px;
  font-weight: 600;
}
.chess-dex.shell .off-tag {
  left: 4px;
  top: 4px;
  padding: 1px 4px;
  border-radius: 3px;
  background: rgba(10, 12, 15, 0.72);
  color: #b8bfc9;
  font-size: 9.5px;
  font-weight: 500;
}
</style>
