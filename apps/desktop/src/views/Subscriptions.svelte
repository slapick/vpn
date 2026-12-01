<script lang="ts">
  import { store } from "../lib/store.svelte";
  import * as api from "../lib/api";
  import Icon from "../lib/components/Icon.svelte";
  import Modal from "../lib/components/Modal.svelte";
  import Toggle from "../lib/components/Toggle.svelte";
  import { formatBytes, formatDate, relativeTime } from "../lib/format";
  import type { SubscriptionView } from "../lib/types";

  let addOpen = $state(false);
  let editOpen = $state(false);
  let confirmOpen = $state(false);
  let pendingDelete = $state<string | null>(null);

  let newName = $state("");
  let newUrl = $state("");
  let editId = $state("");
  let editName = $state("");
  let editUrl = $state("");

  const snapshot = $derived(store.snapshot);
  const subscriptions = $derived(snapshot?.subscriptions ?? []);
  const refreshHours = $derived(snapshot?.settings.subscription_refresh_hours ?? 12);

  /** Used traffic in bytes. */
  function used(subscription: SubscriptionView): number {
    return (subscription.userinfo?.upload ?? 0) + (subscription.userinfo?.download ?? 0);
  }

  /** CSS width of the quota bar. */
  function quotaWidth(subscription: SubscriptionView): string {
    const total = subscription.userinfo?.total ?? 0;
    if (!total) return "0%";
    return Math.min(100, (used(subscription) / total) * 100).toFixed(1) + "%";
  }

  async function addSubscription() {
    if (!newUrl.trim()) {
      store.notify("Укажите URL подписки", "error");
      return;
    }
    const name = newName.trim() || "Подписка";
    const result = await store.run(() => api.addSubscription(name, newUrl.trim()), {
      snapshot: true,
      success: "Подписка добавлена",
    });
    if (result) {
      addOpen = false;
      newName = "";
      newUrl = "";
    }
  }

  function startEdit(id: string) {
    const subscription = subscriptions.find((item) => item.id === id);
    if (!subscription) return;
    editId = id;
    editName = subscription.name;
    editUrl = "";
    editOpen = true;
  }

  async function saveEdit() {
    await store.run(
      () => api.updateSubscription(editId, editName, editUrl.trim() ? editUrl.trim() : null),
      { snapshot: true, success: "Сохранено" },
    );
    editOpen = false;
  }

  function askDelete(id: string) {
    pendingDelete = id;
    confirmOpen = true;
  }

  async function confirmDelete() {
    const id = pendingDelete;
    if (!id) return;
    await store.run(() => api.removeSubscription(id), {
      snapshot: true,
      success: "Подписка удалена",
    });
    confirmOpen = false;
    pendingDelete = null;
  }

  async function setInterval(hours: number) {
    const settings = snapshot?.settings;
    if (!settings) return;
    await store.saveSettings({ ...settings, subscription_refresh_hours: hours });
  }
</script>

<header class="spread fade-in">
  <div>
    <h1>Подписки</h1>
    <p class="muted">sing-box JSON или base64-список ссылок. URL хранится в Windows Credential Manager.</p>
  </div>
  <div class="row">
    <button class="btn" onclick={() => store.run(api.refreshAllSubscriptions, { snapshot: true, success: "Обновлено" })}>
      <Icon name="refresh" /> Обновить всё
    </button>
    <button class="btn primary" onclick={() => (addOpen = true)}>
      <Icon name="plus" /> Добавить
    </button>
  </div>
</header>

<section class="card interval fade-in">
  <div class="spread">
    <div>
      <h3>Автообновление</h3>
      <p class="muted small">Фоновый воркер обновляет подписки по расписанию, пока клиент запущен.</p>
    </div>
    <select
      class="select compact"
      value={String(refreshHours)}
      onchange={(event) => void setInterval(Number((event.currentTarget as HTMLSelectElement).value))}
    >
      <option value="0">Выключено</option>
      <option value="1">Каждый час</option>
      <option value="6">Каждые 6 часов</option>
      <option value="12">Каждые 12 часов</option>
      <option value="24">Раз в сутки</option>
      <option value="72">Раз в 3 дня</option>
    </select>
  </div>
</section>

{#if subscriptions.length === 0}
  <section class="empty card fade-in">
    <Icon name="list" size={28} />
    <h3>Пока нет подписок</h3>
    <p class="muted">
      Добавьте ссылку на подписку — клиент сам определит формат (sing-box JSON или base64-список
      share-ссылок) и импортирует серверы.
    </p>
    <button class="btn primary" onclick={() => (addOpen = true)}>
      <Icon name="plus" /> Добавить подписку
    </button>
  </section>
{:else}
  <div class="list">
    {#each subscriptions as subscription (subscription.id)}
      <article class="card sub fade-in" class:disabled={!subscription.enabled}>
        <div class="sub-head">
          <div class="title-row">
            <Toggle
              checked={subscription.enabled}
              label={"Подписка " + subscription.name}
              onchange={(value) =>
                store.run(() => api.setSubscriptionEnabled(subscription.id, value), { snapshot: true })}
            />
            <div>
              <h3>{subscription.name}</h3>
              <div class="muted mono small">{subscription.url_hint ?? "URL отсутствует в Credential Manager"}</div>
            </div>
          </div>
          <div class="row">
            <button
              class="btn icon"
              title="Обновить"
              disabled={store.busy}
              onclick={() => store.run(() => api.refreshSubscription(subscription.id), { snapshot: true, success: "Обновлено" })}
            >
              <Icon name="refresh" />
            </button>
            <button class="btn icon" title="Изменить" onclick={() => startEdit(subscription.id)}>
              <Icon name="edit" />
            </button>
            <button class="btn icon danger" title="Удалить" onclick={() => askDelete(subscription.id)}>
              <Icon name="trash" />
            </button>
          </div>
        </div>

        <div class="facts">
          <div class="badge"><Icon name="list" size={13} /> {subscription.outbound_count} серверов</div>
          {#if subscription.format}
            <div class="badge">{subscription.format}</div>
          {/if}
          <div class="badge">обновлено {relativeTime(subscription.last_updated)}</div>
          <div class="badge">снимков: {subscription.history.length}</div>
          {#if !subscription.has_url}
            <div class="badge bad">нет URL</div>
          {/if}
        </div>

        {#if subscription.userinfo && subscription.userinfo.total}
          <div class="quota">
            <div class="spread small">
              <span class="muted">Трафик</span>
              <span class="mono">
                {formatBytes(used(subscription))}
                / {formatBytes(subscription.userinfo.total)}
              </span>
            </div>
            <div class="bar">
              <div class="fill" style:width={quotaWidth(subscription)}></div>
            </div>
          </div>
        {/if}

        {#if subscription.userinfo?.expire}
          <div class="small muted">Действует до {formatDate(subscription.userinfo.expire)}</div>
        {/if}

        {#if subscription.last_error}
          <div class="error-box">
            <Icon name="alert" size={14} />
            <span>{subscription.last_error}</span>
          </div>
        {/if}
      </article>
    {/each}
  </div>
{/if}

<Modal bind:open={addOpen} title="Новая подписка">
  <div class="form">
    <label>
      <span class="label">Название</span>
      <input class="input" bind:value={newName} placeholder="Например, Provider A" />
    </label>
    <label>
      <span class="label">URL подписки</span>
      <input class="input" bind:value={newUrl} placeholder="https://provider.example/sub?token=…" />
    </label>
    <p class="muted small">
      URL сохраняется в Windows Credential Manager и не попадает в state.json.
    </p>
  </div>
  {#snippet footer()}
    <button class="btn ghost" onclick={() => (addOpen = false)}>Отмена</button>
    <button class="btn primary" onclick={addSubscription} disabled={store.busy}>Добавить</button>
  {/snippet}
</Modal>

<Modal bind:open={editOpen} title="Изменить подписку">
  <div class="form">
    <label>
      <span class="label">Название</span>
      <input class="input" bind:value={editName} />
    </label>
    <label>
      <span class="label">Новый URL (необязательно)</span>
      <input class="input" bind:value={editUrl} placeholder="Оставьте пустым, чтобы не менять" />
    </label>
  </div>
  {#snippet footer()}
    <button class="btn ghost" onclick={() => (editOpen = false)}>Отмена</button>
    <button class="btn primary" onclick={saveEdit} disabled={store.busy}>Сохранить</button>
  {/snippet}
</Modal>

<Modal bind:open={confirmOpen} title="Удалить подписку?">
  <p class="muted">
    Будут удалены метаданные, история снимков и запись в Credential Manager. Это действие
    необратимо.
  </p>
  {#snippet footer()}
    <button class="btn ghost" onclick={() => (confirmOpen = false)}>Отмена</button>
    <button class="btn danger" onclick={confirmDelete} disabled={store.busy}>Удалить</button>
  {/snippet}
</Modal>

<style>
  .interval {
    padding: 16px 20px;
  }

  .compact {
    width: auto;
    min-width: 170px;
  }

  .small {
    font-size: 12px;
  }

  .list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .sub {
    display: flex;
    flex-direction: column;
    gap: 12px;
    transition: opacity 0.2s ease;
  }

  .sub.disabled {
    opacity: 0.55;
  }

  .sub-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .badge.bad {
    color: var(--danger);
    background: rgba(248, 113, 113, 0.14);
  }

  .quota {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .bar {
    height: 6px;
    border-radius: 999px;
    background: var(--panel-strong);
    overflow: hidden;
  }

  .fill {
    height: 100%;
    background: linear-gradient(90deg, var(--accent), var(--accent-2));
  }

  .error-box {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: 12px;
    background: rgba(248, 113, 113, 0.1);
    border: 1px solid rgba(248, 113, 113, 0.3);
    color: var(--danger);
    font-size: 12px;
  }

  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    text-align: center;
    padding: 44px 24px;
  }

  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
</style>
