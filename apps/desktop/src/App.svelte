<script lang="ts">
  import { onMount } from "svelte";
  import { store } from "./lib/store.svelte";
  import Icon from "./lib/components/Icon.svelte";
  import Home from "./views/Home.svelte";
  import Subscriptions from "./views/Subscriptions.svelte";
  import Routing from "./views/Routing.svelte";
  import Settings from "./views/Settings.svelte";
  import Logs from "./views/Logs.svelte";

  type View = "home" | "subs" | "routing" | "settings" | "logs";

  let view = $state<View>("home");

  const nav: { id: View; label: string; icon: string }[] = [
    { id: "home", label: "Главная", icon: "home" },
    { id: "subs", label: "Подписки", icon: "list" },
    { id: "routing", label: "Маршрутизация", icon: "route" },
    { id: "settings", label: "Настройки", icon: "settings" },
    { id: "logs", label: "Журнал", icon: "terminal" },
  ];

  const status = $derived(store.snapshot?.status ?? "stopped");
  const statusText = $derived(
    {
      stopped: "Отключено",
      starting: "Подключение…",
      running: "Защищено",
      stopping: "Отключение…",
      failed: "Ошибка",
    }[status] ?? "Неизвестно",
  );

  onMount(() => {
    void store.init();
    return () => store.stopPolling();
  });
</script>

<div class="shell">
  <aside class="sidebar">
    <div class="brand">
      <div class="logo"><Icon name="bolt" size={20} /></div>
      <div>
        <div class="brand-name">SlapVPN</div>
        <div class="brand-sub">sing-box core</div>
      </div>
    </div>

    <nav>
      {#each nav as item (item.id)}
        <button
          class="nav-item"
          class:active={view === item.id}
          onclick={() => (view = item.id)}
        >
          <Icon name={item.icon} />
          <span>{item.label}</span>
          {#if item.id === "subs" && (store.snapshot?.subscriptions.length ?? 0) > 0}
            <span class="count">{store.snapshot?.subscriptions.length}</span>
          {/if}
        </button>
      {/each}
    </nav>

    <div class="sidebar-footer">
      <button class="status-chip" onclick={() => (view = "home")}>
        <span class="dot" class:on={status === "running"} class:busy={status === "starting" || status === "stopping"}></span>
        <span>{statusText}</span>
      </button>
      <button class="btn icon ghost" aria-label="Сменить тему" onclick={() => store.toggleTheme()}>
        <Icon name={store.theme === "dark" ? "sun" : "moon"} />
      </button>
    </div>
  </aside>

  <main class="content">
    {#if store.error}
      <div class="banner error">
        <Icon name="alert" />
        <span>{store.error}</span>
      </div>
    {/if}

    {#if store.loading}
      <div class="loading">
        <div class="spinner"></div>
        <span>Загрузка состояния…</span>
      </div>
    {:else if store.snapshot}
      {#if view === "home"}
        <Home onNavigate={(next) => (view = next)} />
      {:else if view === "subs"}
        <Subscriptions />
      {:else if view === "routing"}
        <Routing />
      {:else if view === "settings"}
        <Settings />
      {:else if view === "logs"}
        <Logs />
      {/if}
    {/if}
  </main>
</div>

<div class="toasts">
  {#each store.toasts as toast (toast.id)}
    <div class="toast" class:error={toast.kind === "error"} class:success={toast.kind === "success"}>
      <span>{toast.text}</span>
      <button class="btn icon ghost" aria-label="Закрыть" onclick={() => store.dismissToast(toast.id)}>
        <Icon name="x" size={14} />
      </button>
    </div>
  {/each}
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: 236px 1fr;
    height: 100vh;
  }

  .sidebar {
    background: var(--sidebar);
    border-right: 1px solid var(--border);
    padding: 22px 16px;
    display: flex;
    flex-direction: column;
    gap: 26px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 6px;
  }

  .logo {
    width: 38px;
    height: 38px;
    border-radius: 12px;
    display: grid;
    place-items: center;
    color: #fff;
    background: linear-gradient(135deg, var(--accent), var(--accent-2));
    box-shadow: 0 8px 20px rgba(124, 140, 255, 0.35);
  }

  .brand-name {
    font-weight: 650;
    letter-spacing: -0.01em;
  }

  .brand-sub {
    font-size: 11px;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.08em;
  }

  nav {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1;
  }

  .nav-item {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    border-radius: 12px;
    color: var(--muted);
    font-weight: 500;
    transition: background 0.18s ease, color 0.18s ease, transform 0.18s ease;
    text-align: left;
  }

  .nav-item:hover {
    background: var(--panel);
    color: var(--text);
  }

  .nav-item.active {
    background: var(--panel-strong);
    color: var(--text);
  }

  .nav-item.active::before {
    content: "";
    position: absolute;
    left: 0;
    width: 3px;
    height: 22px;
    border-radius: 999px;
    background: linear-gradient(180deg, var(--accent), var(--accent-2));
  }

  .nav-item {
    position: relative;
  }

  .count {
    margin-left: auto;
    font-size: 11px;
    padding: 1px 8px;
    border-radius: 999px;
    background: var(--panel-strong);
  }

  .sidebar-footer {
    display: flex;
    align-items: center;
    gap: 8px;
    justify-content: space-between;
  }

  .status-chip {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 7px 12px;
    border-radius: 999px;
    background: var(--panel);
    border: 1px solid var(--border);
    color: var(--muted);
    font-size: 12px;
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--muted);
  }

  .dot.on {
    background: var(--success);
    box-shadow: 0 0 0 4px rgba(52, 211, 153, 0.16);
  }

  .dot.busy {
    background: var(--warning);
    animation: pulse 1.2s ease-in-out infinite;
  }

  @keyframes pulse {
    50% {
      opacity: 0.35;
    }
  }

  .content {
    padding: 28px 32px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .banner {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 16px;
    border-radius: 14px;
    border: 1px solid rgba(248, 113, 113, 0.35);
    background: rgba(248, 113, 113, 0.1);
    color: var(--danger);
  }

  .loading {
    flex: 1;
    display: grid;
    place-items: center;
    gap: 12px;
    color: var(--muted);
    align-content: center;
  }

  .spinner {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    border: 2px solid var(--panel-strong);
    border-top-color: var(--accent);
    animation: spin 0.9s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .toasts {
    position: fixed;
    right: 22px;
    bottom: 22px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    z-index: 80;
    max-width: 420px;
  }

  .toast {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 16px;
    border-radius: 14px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    box-shadow: var(--shadow);
    animation: slide-in 0.22s ease both;
  }

  .toast.error {
    border-color: rgba(248, 113, 113, 0.45);
    color: var(--danger);
  }

  .toast.success {
    border-color: rgba(52, 211, 153, 0.4);
    color: var(--success);
  }

  @keyframes slide-in {
    from {
      opacity: 0;
      transform: translateY(10px);
    }
  }
</style>
