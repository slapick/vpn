<script lang="ts">
  import { store } from "../lib/store.svelte";
  import * as api from "../lib/api";
  import Icon from "../lib/components/Icon.svelte";
  import Modal from "../lib/components/Modal.svelte";
  import { daysLeft, formatBytes, formatDay, formatSpeed, relativeTime } from "../lib/format";

  interface Props {
    onNavigate: (view: "subs" | "settings") => void;
  }
  let { onNavigate }: Props = $props();

  let dryRunOpen = $state(false);
  let dryRunJson = $state("");
  let dryRunLoading = $state(false);

  const snapshot = $derived(store.snapshot);
  const status = $derived(snapshot?.status ?? "stopped");
  const busy = $derived(store.busy || status === "starting" || status === "stopping");
  const connected = $derived(status === "running");

  const activeSubscription = $derived(
    snapshot?.subscriptions
      .filter((subscription) => subscription.enabled && subscription.userinfo)
      .sort((a, b) => (a.userinfo?.expire ?? Infinity) - (b.userinfo?.expire ?? Infinity))[0] ?? null,
  );

  const quotaRatio = $derived.by(() => {
    const info = activeSubscription?.userinfo;
    if (!info?.total) return 0;
    const used = (info.upload ?? 0) + (info.download ?? 0);
    return Math.min(1, used / info.total);
  });

  const expiryDays = $derived(daysLeft(activeSubscription?.userinfo?.expire ?? null));

  async function openDryRun() {
    dryRunOpen = true;
    dryRunLoading = true;
    try {
      dryRunJson = await api.dryRun();
    } catch (error) {
      dryRunJson = String(error);
    } finally {
      dryRunLoading = false;
    }
  }

  async function refreshAll() {
    await store.run(api.refreshAllSubscriptions, {
      snapshot: true,
      success: "Подписки обновлены",
    });
  }
</script>

<section class="hero card fade-in">
  <div class="hero-main">
    <button
      class="power"
      class:on={connected}
      class:busy
      disabled={busy}
      aria-label={connected ? "Отключить" : "Подключить"}
      onclick={() => store.toggleCore()}
    >
      <span class="ring"></span>
      <Icon name="power" size={34} stroke={2} />
    </button>
    <div class="hero-text">
      <div class="status-line">
        <span class="state" class:on={connected}>{snapshot?.status_label ?? "Отключено"}</span>
        {#if snapshot?.is_elevated}
          <span class="badge"><Icon name="shield" size={13} /> admin</span>
        {/if}
      </div>
      <div class="muted">
        {#if snapshot?.settings.tun_enabled}
          TUN-режим · весь трафик системы
        {:else}
          Прокси-режим · 127.0.0.1:{snapshot?.settings.proxy.mixed_port}
        {/if}
      </div>
      {#if snapshot?.status_detail}
        <div class="error-text">{snapshot.status_detail}</div>
      {/if}
    </div>
  </div>

  <div class="server">
    <label class="label" for="server-select">Сервер</label>
    <select
      id="server-select"
      class="select"
      value={snapshot?.selected_outbound ?? ""}
      onchange={(event) => {
        const tag = (event.currentTarget as HTMLSelectElement).value;
        if (tag) void store.run(() => api.selectOutbound(tag), { snapshot: true });
      }}
    >
      {#if (snapshot?.outbounds.length ?? 0) > 0}
        <option value="auto">Авто — самый быстрый из доступных</option>
      {/if}
      {#each snapshot?.outbounds ?? [] as outbound (outbound.tag)}
        <option value={outbound.tag}>
          {outbound.label} — {outbound.kind} · {outbound.endpoint}
        </option>
      {:else}
        <option value="">Нет серверов — добавьте подписку</option>
      {/each}
    </select>
  </div>
</section>

{#if snapshot && !snapshot.is_elevated && snapshot.settings.tun_enabled}
  <div class="banner warn fade-in">
    <Icon name="alert" />
    <div class="grow">
      <strong>TUN требует прав администратора.</strong>
      <span class="muted"> Без них sing-box не сможет создать виртуальный адаптер.</span>
    </div>
    <button class="btn" onclick={() => store.run(api.requestElevation, { success: "Перезапуск…" })}>
      Перезапустить с UAC
    </button>
  </div>
{/if}

<section class="traffic">
  <div class="card metric fade-in">
    <div class="metric-icon"><Icon name="download" /></div>
    <div>
      <div class="metric-label">Скачивание</div>
      <div class="metric-value">{formatSpeed(snapshot?.traffic.down_bps ?? 0)}</div>
    </div>
  </div>
  <div class="card metric fade-in">
    <div class="metric-icon"><Icon name="upload" /></div>
    <div>
      <div class="metric-label">Отдача</div>
      <div class="metric-value">{formatSpeed(snapshot?.traffic.up_bps ?? 0)}</div>
    </div>
  </div>
  <div class="card metric fade-in">
    <div class="metric-icon"><Icon name="bolt" /></div>
    <div>
      <div class="metric-label">Всего принято</div>
      <div class="metric-value">{formatBytes(snapshot?.traffic.total_down ?? 0)}</div>
    </div>
  </div>
  <div class="card metric fade-in">
    <div class="metric-icon"><Icon name="bolt" /></div>
    <div>
      <div class="metric-label">Всего отдано</div>
      <div class="metric-value">{formatBytes(snapshot?.traffic.total_up ?? 0)}</div>
    </div>
  </div>
</section>

<div class="columns">
  <section class="card fade-in">
    <div class="spread">
      <h2>Подписка</h2>
      <button class="btn ghost" onclick={() => onNavigate("subs")}>
        Управление
      </button>
    </div>

    {#if activeSubscription}
      <div class="sub-name">{activeSubscription.name}</div>
      <div class="muted mono">
        {activeSubscription.url_hint ?? "URL скрыт"} · обновлено {relativeTime(activeSubscription.last_updated)}
      </div>

      <div class="quota">
        <div class="spread">
          <span class="muted">Трафик</span>
          <span class="mono">
            {formatBytes((activeSubscription.userinfo?.upload ?? 0) + (activeSubscription.userinfo?.download ?? 0))}
            {#if activeSubscription.userinfo?.total}
              / {formatBytes(activeSubscription.userinfo.total)}
            {/if}
          </span>
        </div>
        <div class="bar">
          <div class="fill" style:width={(quotaRatio * 100).toFixed(1) + "%"}></div>
        </div>
      </div>

      <div class="expiry">
        <div>
          <div class="metric-label">Действует до</div>
          <div class="expiry-value">{formatDay(activeSubscription.userinfo?.expire ?? null)}</div>
        </div>
        {#if expiryDays !== null}
          <span class="badge" class:warn={expiryDays <= 5} class:bad={expiryDays < 0}>
            {expiryDays < 0 ? "истекла" : expiryDays + " дн."}
          </span>
        {/if}
      </div>
    {:else}
      <p class="muted">
        Нет активной подписки с данными о трафике. Добавьте подписку на экране «Подписки».
      </p>
    {/if}
  </section>

  <section class="card fade-in">
    <h2>Быстрые действия</h2>
    <div class="actions">
      <button class="btn" onclick={refreshAll} disabled={store.busy}>
        <Icon name="refresh" /> Обновить подписки
      </button>
      <button class="btn" onclick={openDryRun}>
        <Icon name="eye" /> Показать итоговый JSON
      </button>
      <button class="btn" onclick={() => onNavigate("settings")}>
        <Icon name="settings" /> Настройки
      </button>
      <button class="btn ghost" onclick={() => store.run(api.openDataDir)}>
        <Icon name="folder" /> Папка данных
      </button>
    </div>
    <div class="meta">
      <div><span class="muted">Ядро:</span> <span class="mono">{snapshot?.core_version ?? "не найдено"}</span></div>
      <div><span class="muted">Конфиг:</span> <span class="mono">{snapshot?.config_path}</span></div>
    </div>
  </section>
</div>

<Modal bind:open={dryRunOpen} title="Итоговый config.json" wide>
  {#if dryRunLoading}
    <p class="muted">Генерация…</p>
  {:else}
    <pre class="json mono">{dryRunJson}</pre>
  {/if}
</Modal>

<style>
  .hero {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 28px;
    flex-wrap: wrap;
  }

  .hero-main {
    display: flex;
    align-items: center;
    gap: 22px;
  }

  .power {
    position: relative;
    width: 78px;
    height: 78px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--muted);
    background: var(--panel-strong);
    border: 1px solid var(--border);
    transition: color 0.25s ease, transform 0.2s ease, background 0.25s ease;
  }

  .power:hover:not(:disabled) {
    transform: scale(1.03);
  }

  .power.on {
    color: #06101a;
    background: linear-gradient(135deg, var(--accent), var(--accent-2));
    border-color: transparent;
    box-shadow: 0 14px 40px rgba(56, 189, 248, 0.28);
  }

  .power .ring {
    position: absolute;
    inset: -8px;
    border-radius: 50%;
    border: 1px solid var(--border);
    opacity: 0;
  }

  .power.on .ring {
    opacity: 1;
    animation: halo 2.6s ease-in-out infinite;
  }

  .power.busy .ring {
    opacity: 1;
    border-color: var(--accent);
    border-top-color: transparent;
    animation: spin 1s linear infinite;
  }

  @keyframes halo {
    50% {
      transform: scale(1.06);
      opacity: 0.4;
    }
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .status-line {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 4px;
  }

  .state {
    font-size: 22px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }

  .state.on {
    background: linear-gradient(120deg, var(--accent), var(--accent-2));
    -webkit-background-clip: text;
    background-clip: text;
    color: transparent;
  }

  .error-text {
    color: var(--danger);
    font-size: 12px;
    margin-top: 6px;
    max-width: 460px;
  }

  .server {
    min-width: 320px;
    flex: 0 1 380px;
  }

  .traffic {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 14px;
  }

  .metric {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 16px 18px;
  }

  .metric-icon {
    width: 38px;
    height: 38px;
    border-radius: 12px;
    display: grid;
    place-items: center;
    background: var(--panel-strong);
    color: var(--accent-2);
  }

  .metric-label {
    font-size: 12px;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }

  .metric-value {
    font-size: 18px;
    font-weight: 620;
    font-variant-numeric: tabular-nums;
  }

  .columns {
    display: grid;
    grid-template-columns: 1.15fr 1fr;
    gap: 16px;
  }

  @media (max-width: 980px) {
    .columns {
      grid-template-columns: 1fr;
    }
  }

  .sub-name {
    font-size: 17px;
    font-weight: 600;
    margin-top: 14px;
  }

  .quota {
    margin-top: 18px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .bar {
    height: 8px;
    border-radius: 999px;
    background: var(--panel-strong);
    overflow: hidden;
  }

  .fill {
    height: 100%;
    border-radius: 999px;
    background: linear-gradient(90deg, var(--accent), var(--accent-2));
    transition: width 0.5s ease;
  }

  .expiry {
    margin-top: 20px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .expiry-value {
    font-weight: 600;
  }

  .badge.warn {
    color: var(--warning);
    background: rgba(251, 191, 36, 0.14);
  }

  .badge.bad {
    color: var(--danger);
    background: rgba(248, 113, 113, 0.14);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 16px;
  }

  .meta {
    margin-top: 18px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12px;
    word-break: break-all;
  }

  .banner {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 14px 18px;
    border-radius: 14px;
    border: 1px solid rgba(251, 191, 36, 0.35);
    background: rgba(251, 191, 36, 0.1);
    color: var(--warning);
  }

  .grow {
    flex: 1;
  }

  .json {
    margin: 0;
    padding: 16px;
    border-radius: 14px;
    background: var(--bg);
    border: 1px solid var(--border);
    overflow: auto;
    max-height: 56vh;
    white-space: pre;
  }
</style>
