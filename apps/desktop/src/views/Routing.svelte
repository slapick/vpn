<script lang="ts">
  import { store } from "../lib/store.svelte";
  import * as api from "../lib/api";
  import Icon from "../lib/components/Icon.svelte";
  import Modal from "../lib/components/Modal.svelte";
  import Toggle from "../lib/components/Toggle.svelte";
  import { ruleKindLabel, targetLabel } from "../lib/format";
  import type { RoutingGroup, RoutingRule, RuleKind, RuleTarget, SplitTunnel } from "../lib/types";

  let groups = $state<RoutingGroup[]>([]);
  let split = $state<SplitTunnel>({ enabled: false, vpn_only: [], direct_only: [] });
  let initialized = $state(false);
  let dirty = $state(false);
  let dragFrom = $state<number | null>(null);

  let newGroupOpen = $state(false);
  let newGroupName = $state("");
  let newGroupTarget = $state("block");

  let dryRunOpen = $state(false);
  let dryRunJson = $state("");

  let drafts = $state<Record<string, { kind: RuleKind; value: string }>>({});

  $effect(() => {
    if (!initialized && store.snapshot) {
      groups = structuredClone(store.snapshot.groups);
      split = structuredClone(store.snapshot.settings.split_tunnel);
      drafts = Object.fromEntries(
        groups.map((group) => [group.id, { kind: "domain_suffix" as RuleKind, value: "" }]),
      );
      initialized = true;
    }
  });

  const targetOptions: { value: string; label: string }[] = [
    { value: "proxy", label: "VPN (proxy)" },
    { value: "direct", label: "Direct" },
    { value: "block", label: "Block" },
  ];

  function toTarget(value: string): RuleTarget {
    if (value === "proxy") return { proxy: null };
    if (value === "direct") return { direct: null };
    if (value === "block") return { block: null };
    return { outbound: value };
  }

  function fromTarget(target: RuleTarget): string {
    if ("proxy" in target) return "proxy";
    if ("direct" in target) return "direct";
    if ("block" in target) return "block";
    return target.outbound;
  }

  function markDirty() {
    dirty = true;
  }

  /** Read-only access used during rendering. */
  function draftFor(groupId: string) {
    return drafts[groupId] ?? { kind: "domain_suffix" as RuleKind, value: "" };
  }

  /** Mutating access used from event handlers. */
  function ensureDraft(groupId: string) {
    drafts[groupId] ??= { kind: "domain_suffix", value: "" };
    return drafts[groupId];
  }

  function addRule(group: RoutingGroup) {
    const draft = ensureDraft(group.id);
    const value = draft.value.trim();
    if (!value) return;
    const rule: RoutingRule = {
      id: crypto.randomUUID(),
      kind: draft.kind,
      value,
      enabled: true,
    };
    group.rules = [...group.rules, rule];
    draft.value = "";
    markDirty();
  }

  function removeRule(group: RoutingGroup, ruleId: string) {
    group.rules = group.rules.filter((rule) => rule.id !== ruleId);
    markDirty();
  }

  function addGroup() {
    const name = newGroupName.trim();
    if (!name) return;
    const group: RoutingGroup = {
      id: crypto.randomUUID(),
      name,
      enabled: true,
      target: toTarget(newGroupTarget),
      rules: [],
    };
    groups = [...groups, group];
    drafts = { ...drafts, [group.id]: { kind: "domain_suffix", value: "" } };
    newGroupName = "";
    newGroupOpen = false;
    markDirty();
  }

  function removeGroup(id: string) {
    groups = groups.filter((group) => group.id !== id);
    markDirty();
  }

  function onDrop(index: number) {
    if (dragFrom === null || dragFrom === index) return;
    const next = [...groups];
    const [moved] = next.splice(dragFrom, 1);
    next.splice(index, 0, moved);
    groups = next;
    dragFrom = null;
    markDirty();
  }

  function reset() {
    if (!store.snapshot) return;
    groups = structuredClone(store.snapshot.groups);
    split = structuredClone(store.snapshot.settings.split_tunnel);
    dirty = false;
  }

  async function save() {
    await store.saveGroups(groups);
    if (store.snapshot) {
      await store.saveSettings({ ...store.snapshot.settings, split_tunnel: split });
    }
    dirty = false;
  }

  async function openDryRun() {
    dryRunOpen = true;
    dryRunJson = "Генерация…";
    try {
      dryRunJson = await api.dryRun();
    } catch (error) {
      dryRunJson = String(error);
    }
  }
</script>

<header class="spread fade-in">
  <div>
    <h1>Маршрутизация</h1>
    <p class="muted">Правила проверяются сверху вниз, первое совпадение выигрывает. Последнее слово — за VPN.</p>
  </div>
  <div class="row">
    <button class="btn" onclick={openDryRun}><Icon name="eye" /> Dry-run</button>
    <button class="btn" onclick={reset} disabled={!dirty}>Сбросить</button>
    <button class="btn primary" onclick={save} disabled={!dirty || store.busy}>
      <Icon name="check" /> Сохранить
    </button>
  </div>
</header>

{#if dirty}
  <div class="banner fade-in">Есть несохранённые изменения — ядро перезапустится после сохранения.</div>
{/if}

<section class="card fade-in">
  <div class="spread">
    <div>
      <h3>Per-app split tunneling</h3>
      <p class="muted small">
        Списки имеют наивысший приоритет и переопределяют группы правил. Только имена .exe, без путей.
      </p>
    </div>
    <Toggle bind:checked={split.enabled} onchange={markDirty} label="Split tunneling" />
  </div>

  {#if split.enabled}
    <div class="split-grid">
      <label class="split-box">
        <span class="label"><Icon name="shield" size={13} /> Только через VPN</span>
        <textarea
          class="input mono"
          rows="6"
          placeholder="firefox.exe&#10;telegram.exe"
          value={split.vpn_only.join("\n")}
          oninput={(event) => {
            split.vpn_only = (event.currentTarget as HTMLTextAreaElement).value
              .split("\n")
              .map((line) => line.trim())
              .filter(Boolean);
            markDirty();
          }}
        ></textarea>
      </label>
      <label class="split-box">
        <span class="label"><Icon name="download" size={13} /> Только напрямую</span>
        <textarea
          class="input mono"
          rows="6"
          placeholder="qbittorrent.exe&#10;steam.exe"
          value={split.direct_only.join("\n")}
          oninput={(event) => {
            split.direct_only = (event.currentTarget as HTMLTextAreaElement).value
              .split("\n")
              .map((line) => line.trim())
              .filter(Boolean);
            markDirty();
          }}
        ></textarea>
      </label>
    </div>
  {/if}
</section>

<div class="groups">
  {#each groups as group, index (group.id)}
    <article
      class="card group fade-in"
      class:off={!group.enabled}
      draggable="true"
      ondragstart={() => (dragFrom = index)}
      ondragover={(event) => event.preventDefault()}
      ondrop={() => onDrop(index)}
    >
      <div class="group-head">
        <div class="grip" title="Перетащите, чтобы изменить приоритет">
          <Icon name="grip" />
        </div>
        <div class="priority">{index + 1}</div>
        <input
          class="group-name"
          bind:value={group.name}
          oninput={markDirty}
          aria-label="Название группы"
        />
        <select
          class="select target"
          value={fromTarget(group.target)}
          onchange={(event) => {
            group.target = toTarget((event.currentTarget as HTMLSelectElement).value);
            markDirty();
          }}
        >
          {#each targetOptions as option (option.value)}
            <option value={option.value}>{option.label}</option>
          {/each}
        </select>
        <Toggle bind:checked={group.enabled} onchange={markDirty} label="Группа активна" />
        <button class="btn icon danger" title="Удалить группу" onclick={() => removeGroup(group.id)}>
          <Icon name="trash" />
        </button>
      </div>

      <div class="rules">
        {#each group.rules as rule (rule.id)}
          <div class="rule" class:off={!rule.enabled}>
            <Toggle bind:checked={rule.enabled} onchange={markDirty} label="Правило активно" />
            <span class="badge kind">{ruleKindLabel(rule.kind)}</span>
            <span class="mono rule-value">{rule.value}</span>
            <span class="muted small">→ {targetLabel(group.target)}</span>
            <button class="btn icon ghost" title="Удалить правило" onclick={() => removeRule(group, rule.id)}>
              <Icon name="x" size={14} />
            </button>
          </div>
        {:else}
          <p class="muted small">В группе ещё нет правил.</p>
        {/each}

        <div class="rule-add">
          <select
            class="select kind-select"
            value={draftFor(group.id).kind}
            onchange={(event) => {
              ensureDraft(group.id).kind = (event.currentTarget as HTMLSelectElement).value as RuleKind;
              drafts = { ...drafts };
            }}
          >
            <option value="process">Процесс</option>
            <option value="domain">Домен</option>
            <option value="domain_suffix">Суффикс</option>
            <option value="ip_cidr">IP / CIDR</option>
            <option value="geo_ip">geoip</option>
          </select>
          <input
            class="input"
            placeholder={draftFor(group.id).kind === "process"
              ? "firefox.exe"
              : draftFor(group.id).kind === "geo_ip"
                ? "geoip:ru"
                : draftFor(group.id).kind === "ip_cidr"
                  ? "10.0.0.0/8"
                  : "*.ru"}
            value={draftFor(group.id).value}
            oninput={(event) => {
              ensureDraft(group.id).value = (event.currentTarget as HTMLInputElement).value;
              drafts = { ...drafts };
            }}
            onkeydown={(event) => {
              if (event.key === "Enter") addRule(group);
            }}
          />
          <button class="btn" onclick={() => addRule(group)}><Icon name="plus" /> Добавить</button>
        </div>
      </div>
    </article>
  {/each}
</div>

<button class="btn dashed" onclick={() => (newGroupOpen = true)}>
  <Icon name="plus" /> Новая группа правил
</button>

<Modal bind:open={newGroupOpen} title="Новая группа">
  <div class="form">
    <label>
      <span class="label">Название</span>
      <input class="input" bind:value={newGroupName} placeholder="Например, Блок" />
    </label>
    <label>
      <span class="label">Куда направлять совпадения</span>
      <select class="select" bind:value={newGroupTarget}>
        {#each targetOptions as option (option.value)}
          <option value={option.value}>{option.label}</option>
        {/each}
      </select>
    </label>
  </div>
  {#snippet footer()}
    <button class="btn ghost" onclick={() => (newGroupOpen = false)}>Отмена</button>
    <button class="btn primary" onclick={addGroup}>Создать</button>
  {/snippet}
</Modal>

<Modal bind:open={dryRunOpen} title="Итоговый config.json" wide>
  <pre class="json mono">{dryRunJson}</pre>
</Modal>

<style>
  .small {
    font-size: 12px;
  }

  .banner {
    padding: 12px 16px;
    border-radius: 14px;
    border: 1px solid rgba(251, 191, 36, 0.35);
    background: rgba(251, 191, 36, 0.1);
    color: var(--warning);
    font-size: 13px;
  }

  .split-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
    margin-top: 16px;
  }

  @media (max-width: 900px) {
    .split-grid {
      grid-template-columns: 1fr;
    }
  }

  .split-box {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  textarea.input {
    resize: vertical;
    line-height: 1.6;
  }

  .groups {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: 14px;
    cursor: default;
  }

  .group.off {
    opacity: 0.55;
  }

  .group-head {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .grip {
    color: var(--muted);
    cursor: grab;
    display: grid;
    place-items: center;
  }

  .priority {
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    border-radius: 8px;
    background: var(--panel-strong);
    font-size: 12px;
    font-weight: 600;
  }

  .group-name {
    flex: 1;
    background: transparent;
    border: none;
    font-size: 16px;
    font-weight: 600;
    padding: 4px 6px;
    border-radius: 8px;
    min-width: 80px;
  }

  .group-name:focus {
    outline: none;
    background: var(--panel);
  }

  .target {
    width: 150px;
  }

  .rules {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-left: 36px;
  }

  .rule {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
    border-radius: 10px;
    background: var(--panel);
  }

  .rule.off {
    opacity: 0.5;
  }

  .kind {
    min-width: 74px;
    justify-content: center;
  }

  .rule-value {
    flex: 1;
    word-break: break-all;
  }

  .rule-add {
    display: grid;
    grid-template-columns: 130px 1fr auto;
    gap: 8px;
    margin-top: 8px;
  }

  .btn.dashed {
    border-style: dashed;
    justify-content: center;
    padding: 14px;
    border-radius: var(--radius);
  }

  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .json {
    margin: 0;
    padding: 16px;
    border-radius: 14px;
    background: var(--bg);
    border: 1px solid var(--border);
    overflow: auto;
    max-height: 58vh;
    white-space: pre;
  }
</style>
