<script lang="ts">
  import { onMount } from "svelte";
  import * as api from "../lib/api";
  import { store } from "../lib/store.svelte";
  import Icon from "../lib/components/Icon.svelte";
  import type { LogEntry } from "../lib/types";

  let entries = $state<LogEntry[]>([]);
  let filter = $state<"all" | "info" | "warn" | "error">("all");
  let autoScroll = $state(true);
  let timer: ReturnType<typeof setInterval> | null = null;
  let container: HTMLDivElement | undefined = $state();

  const levels = [
    { id: "all", label: "Все" },
    { id: "info", label: "Info" },
    { id: "warn", label: "Warn" },
    { id: "error", label: "Error" },
  ] as const;

  const visible = $derived(
    entries.filter((entry) => {
      if (filter === "all") return true;
      if (filter === "error") return entry.level === "error";
      if (filter === "warn") return entry.level === "warn" || entry.level === "error";
      return true;
    }),
  );

  async function load() {
    try {
      entries = await api.getLogs(600);
      if (autoScroll && container) {
        queueMicrotask(() => {
          container?.scrollTo({ top: container.scrollHeight });
        });
      }
    } catch (error) {
      store.notify(String(error), "error");
    }
  }

  onMount(() => {
    void load();
    timer = setInterval(() => void load(), 2000);
    return () => {
      if (timer) clearInterval(timer);
    };
  });

  function levelClass(level: string) {
    return level;
  }

  function time(ts: number) {
    return new Date(ts).toLocaleTimeString("ru-RU", { hour12: false });
  }
</script>

<header class="spread fade-in">
  <div>
    <h1>Журнал</h1>
    <p class="muted">Info не содержит секретов, Debug маскирует URL и ключи, Trace — сырой вывод ядра.</p>
  </div>
  <div class="row">
    <button class="btn" class:active={autoScroll} onclick={() => (autoScroll = !autoScroll)}>
      <Icon name="download" /> Автоскролл
    </button>
    <button class="btn" onclick={() => void load()}><Icon name="refresh" /> Обновить</button>
    <button class="btn danger" onclick={() => store.run(api.clearLogs, { success: "Очищено" })}>
      <Icon name="trash" /> Очистить
    </button>
  </div>
</header>

<div class="filters fade-in">
  {#each levels as level (level.id)}
    <button class="chip" class:active={filter === level.id} onclick={() => (filter = level.id)}>
      {level.label}
    </button>
  {/each}
  <span class="muted small">{visible.length} строк</span>
</div>

<div class="card log-card fade-in">
  <div class="log scroll-area" bind:this={container}>
    {#each visible as entry, index (index)}
      <div class="line">
        <span class="ts mono">{time(entry.ts_ms)}</span>
        <span class="lvl {levelClass(entry.level)}">{entry.level.toUpperCase()}</span>
        <span class="src">{entry.source === "core" ? "core" : "app"}</span>
        <span class="msg">{entry.message}</span>
      </div>
    {:else}
      <p class="muted empty">Записей пока нет.</p>
    {/each}
  </div>
</div>

<style>
  .filters {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .chip {
    padding: 5px 14px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--panel);
    color: var(--muted);
    font-size: 12px;
  }

  .chip.active {
    color: var(--text);
    border-color: var(--border-strong);
    background: var(--panel-strong);
  }

  .btn.active {
    border-color: var(--accent);
    color: var(--accent);
  }

  .small {
    font-size: 12px;
  }

  .log-card {
    flex: 1;
    min-height: 0;
    padding: 12px;
    display: flex;
  }

  .log {
    width: 100%;
    max-height: calc(100vh - 230px);
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-family: "Cascadia Code", "JetBrains Mono", ui-monospace, monospace;
    font-size: 12px;
  }

  .line {
    display: grid;
    grid-template-columns: 70px 62px 48px 1fr;
    gap: 10px;
    padding: 4px 8px;
    border-radius: 6px;
    align-items: baseline;
  }

  .line:nth-child(odd) {
    background: var(--panel);
  }

  .ts {
    color: var(--muted);
  }

  .lvl {
    font-weight: 600;
  }

  .lvl.info {
    color: var(--accent-2);
  }

  .lvl.warn {
    color: var(--warning);
  }

  .lvl.error {
    color: var(--danger);
  }

  .lvl.debug,
  .lvl.trace {
    color: var(--muted);
  }

  .src {
    color: var(--muted);
    text-transform: uppercase;
    font-size: 10px;
    letter-spacing: 0.06em;
  }

  .msg {
    word-break: break-word;
  }

  .empty {
    padding: 24px;
    text-align: center;
  }
</style>
