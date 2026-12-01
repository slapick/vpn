<script lang="ts">
  import Icon from "./Icon.svelte";

  interface Props {
    title: string;
    open?: boolean;
    wide?: boolean;
    onclose?: () => void;
    children?: import("svelte").Snippet;
    footer?: import("svelte").Snippet;
  }
  let { title, open = $bindable(false), wide = false, onclose, children, footer }: Props = $props();

  function close() {
    open = false;
    onclose?.();
  }
</script>

{#if open}
  <div
    class="backdrop"
    role="presentation"
    onclick={(event) => {
      if (event.target === event.currentTarget) close();
    }}
  >
    <div class="dialog" class:wide role="dialog" aria-modal="true" aria-label={title}>
      <header class="spread">
        <h2>{title}</h2>
        <button class="btn icon ghost" aria-label="Закрыть" onclick={close}>
          <Icon name="x" />
        </button>
      </header>
      <div class="body">
        {@render children?.()}
      </div>
      {#if footer}
        <footer class="footer">{@render footer()}</footer>
      {/if}
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(4, 6, 12, 0.62);
    backdrop-filter: blur(6px);
    display: grid;
    place-items: center;
    padding: 32px;
    z-index: 50;
    animation: fade 0.18s ease;
  }
  .dialog {
    width: min(560px, 100%);
    max-height: 82vh;
    display: flex;
    flex-direction: column;
    gap: 16px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius);
    padding: 22px;
    box-shadow: var(--shadow);
    animation: pop 0.22s cubic-bezier(0.2, 0.9, 0.3, 1.2);
  }
  .dialog.wide {
    width: min(860px, 100%);
  }
  .body {
    overflow: auto;
    min-height: 0;
  }
  .footer {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes pop {
    from {
      opacity: 0;
      transform: scale(0.97) translateY(8px);
    }
  }
</style>
