<!--
  An on/off switch, controlled: clicking asks `onchange(next)` and the switch only moves
  when the caller's `checked` changes. A declined confirmation therefore never leaves it
  showing the wrong state.
-->
<script lang="ts">
  interface Props {
    checked: boolean;
    onchange?: (next: boolean) => void;
    disabled?: boolean;
    label?: string;
    id?: string;
    describedBy?: string;
  }
  let { checked, onchange, disabled = false, label, id, describedBy }: Props = $props();
</script>

<label class="switch" class:disabled>
  <input
    {id}
    type="checkbox"
    role="switch"
    {checked}
    {disabled}
    aria-describedby={describedBy}
    aria-checked={checked}
    onchange={(e) => {
      const next = e.currentTarget.checked;
      e.currentTarget.checked = checked;
      onchange?.(next);
    }}
  />
  <span class="track" aria-hidden="true"><span class="thumb"></span></span>
  {#if label}<span class="text">{label}</span>{/if}
</label>

<style>
  .switch {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    cursor: pointer;
    position: relative;
    min-height: 24px;
  }
  .disabled {
    cursor: not-allowed;
    opacity: 0.55;
  }
  input {
    position: absolute;
    opacity: 0;
    width: 36px;
    height: 20px;
    margin: 0;
    cursor: inherit;
    z-index: 1;
  }
  .track {
    width: 36px;
    height: 20px;
    border-radius: 10px;
    background: var(--field-border);
    position: relative;
    flex: none;
    transition: background 150ms var(--ease);
  }
  .thumb {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.25);
    transition: transform 150ms var(--ease);
  }
  input:checked + .track {
    background: var(--accent);
  }
  input:checked + .track .thumb {
    transform: translateX(16px);
  }
  input:focus-visible + .track {
    box-shadow: var(--focus);
  }
</style>
