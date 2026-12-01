<script lang="ts">
  import { store } from "../lib/store.svelte";
  import * as api from "../lib/api";
  import Icon from "../lib/components/Icon.svelte";
  import Toggle from "../lib/components/Toggle.svelte";
  import type { AppSettings, LogLevel } from "../lib/types";

  let draft = $state<AppSettings | null>(null);
  let initialized = $state(false);
  let dirty = $state(false);

  $effect(() => {
    if (!initialized && store.snapshot) {
      draft = $state.snapshot(store.snapshot.settings);
      initialized = true;
    }
  });

  const snapshot = $derived(store.snapshot);

  function mark() {
    dirty = true;
  }

  function reset() {
    if (!store.snapshot) return;
    draft = $state.snapshot(store.snapshot.settings);
    dirty = false;
  }

  async function save() {
    if (!draft) return;
    await store.saveSettings(draft);
    dirty = false;
  }

  async function elevate() {
    await store.run(api.requestElevation, { success: "Запрос UAC отправлен" });
  }
</script>

<header class="spread fade-in">
  <div>
    <h1>Настройки</h1>
    <p class="muted">Изменения применяются перезапуском ядра с новым конфигом.</p>
  </div>
  <div class="row">
    <button class="btn" onclick={reset} disabled={!dirty}>Сбросить</button>
    <button class="btn primary" onclick={save} disabled={!dirty || store.busy}>
      <Icon name="check" /> Сохранить
    </button>
  </div>
</header>

{#if draft}
  <div class="grid">
    <section class="card fade-in">
      <div class="card-head">
        <h2>Подключение</h2>
        {#if snapshot?.is_elevated}
          <span class="badge ok"><Icon name="shield" size={13} /> администратор</span>
        {:else}
          <span class="badge warn">без прав администратора</span>
        {/if}
      </div>

      <div class="field">
        <div class="spread">
          <div>
            <div class="field-title">TUN-режим</div>
            <p class="muted small">
              Создаёт виртуальный адаптер (auto_route + strict_route) и заворачивает весь трафик.
              Требует прав администратора.
            </p>
          </div>
          <Toggle bind:checked={draft.tun_enabled} onchange={mark} label="TUN" />
        </div>
        {#if draft.tun_enabled && !snapshot?.is_elevated}
          <button class="btn" onclick={elevate}>
            <Icon name="shield" /> Перезапустить с правами администратора
          </button>
        {/if}
      </div>

      <div class="field row">
        <div class="grow">
          <div class="field-title">Порт mixed-прокси</div>
          <p class="muted small">HTTP + SOCKS5 на 127.0.0.1.</p>
        </div>
        <input
          class="input port"
          type="number"
          min="1024"
          max="65535"
          value={draft.proxy.mixed_port}
          oninput={(event) => {
            draft!.proxy.mixed_port = Number((event.currentTarget as HTMLInputElement).value);
            mark();
          }}
        />
      </div>

      <div class="field spread">
        <div>
          <div class="field-title">Подключаться при запуске</div>
          <p class="muted small">Автоматически стартовать ядро после открытия клиента.</p>
        </div>
        <Toggle bind:checked={draft.connect_on_start} onchange={mark} label="Автоподключение" />
      </div>
    </section>

    <section class="card fade-in">
      <h2>DNS</h2>

      <div class="field spread">
        <div>
          <div class="field-title">DNS через VPN</div>
          <p class="muted small">Запросы уходят через прокси, а не напрямую к провайдеру.</p>
        </div>
        <Toggle bind:checked={draft.dns.through_vpn} onchange={mark} label="DNS через VPN" />
      </div>

      <div class="field">
        <div class="field-title">DNS-сервер</div>
        <input
          class="input mono"
          value={draft.dns.server}
          placeholder="https://1.1.1.1/dns-query"
          oninput={(event) => {
            draft!.dns.server = (event.currentTarget as HTMLInputElement).value;
            mark();
          }}
        />
        <p class="muted small">
          Cloudflare DoH по умолчанию. Можно указать <code>tls://1.1.1.1</code> или
          <code>8.8.8.8</code> — транспорт определится по префиксу.
        </p>
      </div>
    </section>

    <section class="card fade-in">
      <h2>Kill-switch</h2>

      <div class="field spread">
        <div>
          <div class="field-title">Блокировать трафик при падении ядра</div>
          <p class="muted small">
            Правило Windows Firewall: весь исходящий трафик блокируется, кроме sing-box. Нужны права
            администратора. Снимается при штатном отключении.
          </p>
        </div>
        <Toggle bind:checked={draft.kill_switch} onchange={mark} label="Kill-switch" />
      </div>

      <div class="hint">
        <Icon name="alert" size={14} />
        <span>
          MVP-ограничение: правило глобальное и остаётся в системе, если клиент упадёт. При следующем
          запуске клиент удаляет устаревшие правила автоматически.
        </span>
      </div>
    </section>

    <section class="card fade-in">
      <h2>Логирование</h2>

      <div class="field">
        <div class="field-title">Уровень</div>
        <select
          class="select"
          value={draft.log.level}
          onchange={(event) => {
            draft!.log.level = (event.currentTarget as HTMLSelectElement).value as LogLevel;
            mark();
          }}
        >
          <option value="info">Info — ключевые события, без секретов</option>
          <option value="debug">Debug — детали, URL и ключи замаскированы</option>
          <option value="trace">Trace — сырой вывод sing-box</option>
        </select>
      </div>

      <div class="field row">
        <div class="grow">
          <div class="field-title">Файлов в ротации</div>
        </div>
        <input
          class="input port"
          type="number"
          min="1"
          max="50"
          value={draft.log.max_files}
          oninput={(event) => {
            draft!.log.max_files = Number((event.currentTarget as HTMLInputElement).value);
            mark();
          }}
        />
      </div>

      <div class="field row">
        <div class="grow">
          <div class="field-title">Размер файла, КБ</div>
        </div>
        <input
          class="input port"
          type="number"
          min="64"
          max="102400"
          value={draft.log.max_size_kb}
          oninput={(event) => {
            draft!.log.max_size_kb = Number((event.currentTarget as HTMLInputElement).value);
            mark();
          }}
        />
      </div>
    </section>

    <section class="card fade-in">
      <h2>Rule-set (SRS)</h2>

      <div class="field">
        <div class="field-title">Базовый URL</div>
        <input
          class="input mono"
          value={draft.rule_set.custom_url ?? draft.rule_set.default_url}
          oninput={(event) => {
            const value = (event.currentTarget as HTMLInputElement).value.trim();
            draft!.rule_set.custom_url = value === draft!.rule_set.default_url ? null : value;
            mark();
          }}
        />
        <p class="muted small">
          По умолчанию: <span class="mono">{draft.rule_set.default_url}</span>. Очистите поле или
          нажмите «Сбросить», чтобы вернуться к дефолту.
        </p>
        <button
          class="btn ghost"
          onclick={() => {
            draft!.rule_set.custom_url = null;
            mark();
          }}
        >
          <Icon name="refresh" /> Вернуть дефолтный URL
        </button>
      </div>

      <div class="field row">
        <div class="grow">
          <div class="field-title">Интервал обновления, часы</div>
        </div>
        <input
          class="input port"
          type="number"
          min="1"
          max="720"
          value={draft.rule_set.update_interval_hours}
          oninput={(event) => {
            draft!.rule_set.update_interval_hours = Number(
              (event.currentTarget as HTMLInputElement).value,
            );
            mark();
          }}
        />
      </div>
    </section>

    <section class="card fade-in">
      <h2>Запуск и система</h2>

      <div class="field spread">
        <div>
          <div class="field-title">Автозапуск</div>
          <p class="muted small">Добавить клиент в автозагрузку Windows.</p>
        </div>
        <Toggle bind:checked={draft.autostart} onchange={mark} label="Автозапуск" />
      </div>

      <div class="field spread">
        <div>
          <div class="field-title">Свёрнутым в трей</div>
          <p class="muted small">Закрытие окна прячет клиент в трей, туннель продолжает работать.</p>
        </div>
        <Toggle bind:checked={draft.start_minimized} onchange={mark} label="Старт в трее" />
      </div>

      <div class="field">
        <div class="field-title">Расположение данных</div>
        <div class="mono path">{snapshot?.data_dir}</div>
        <div class="mono path">{snapshot?.config_path}</div>
        <button class="btn" onclick={() => store.run(api.openDataDir)}>
          <Icon name="folder" /> Открыть папку
        </button>
      </div>

      <div class="field">
        <div class="field-title">Ядро</div>
        <div class="mono path">{snapshot?.core_version ?? "sing-box.exe не найден"}</div>
        <p class="muted small">
          Версия ядра фиксируется скриптом <code>scripts/fetch-sing-box.ps1</code> и не хранится в
          Git.
        </p>
      </div>
    </section>
  </div>
{:else}
  <p class="muted">Загрузка настроек…</p>
{/if}

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(420px, 1fr));
    gap: 16px;
    align-items: start;
  }

  .card {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .field.row {
    flex-direction: row;
    align-items: center;
    gap: 14px;
  }

  /* `.spread` alone would be overridden by the column direction of `.field`. */
  .field.spread {
    flex-direction: row;
    align-items: center;
  }

  .field-title {
    font-weight: 600;
  }

  .small {
    font-size: 12px;
  }

  .grow {
    flex: 1;
  }

  .port {
    width: 110px;
    flex: none;
  }

  .path {
    word-break: break-all;
    color: var(--muted);
  }

  .badge.ok {
    color: var(--success);
    background: rgba(52, 211, 153, 0.14);
  }

  .badge.warn {
    color: var(--warning);
    background: rgba(251, 191, 36, 0.14);
  }

  .hint {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: 12px;
    background: rgba(251, 191, 36, 0.08);
    border: 1px solid rgba(251, 191, 36, 0.25);
    color: var(--warning);
    font-size: 12px;
  }
</style>
