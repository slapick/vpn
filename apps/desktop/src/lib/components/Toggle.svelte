<script lang="ts">
  interface Props {
    checked: boolean;
    disabled?: boolean;
    label?: string;
    onchange?: (value: boolean) => void;
  }
  let { checked = $bindable(false), disabled = false, label = "", onchange }: Props = $props();

  function toggle() {
    if (disabled) return;
    checked = !checked;
    onchange?.(checked);
  }
</script>

<button
  type="button"
  class="switch"
  class:on={checked}
  role="switch"
  aria-checked={checked}
  aria-label={label}
  {disabled}
  onclick={toggle}
>
  <span class="knob"></span>
</button>

<style>
  .switch {
    position: relative;
    width: 46px;
    height: 26px;
    border-radius: 999px;
    background: var(--panel-strong);
    border: 1px solid var(--border);
    transition: background 0.25s ease, border-color 0.25s ease;
    flex: none;
  }
  .switch.on {
    background: linear-gradient(135deg, var(--accent), var(--accent-2));
    border-color: transparent;
  }
  .switch:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }
  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.35);
    transition: transform 0.22s cubic-bezier(0.3, 0.8, 0.4, 1);
  }
  .switch.on .knob {
    transform: translateX(20px);
  }
</style>
