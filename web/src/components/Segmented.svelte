<script lang="ts" generics="T extends string">
  interface Props {
    label: string;
    options: readonly { value: T; text: string }[];
    value: T;
    onchange: (v: T) => void;
  }

  let { label, options, value, onchange }: Props = $props();
</script>

<div class="segmented" role="group" aria-label={label}>
  {#each options as o (o.value)}
    <button type="button" aria-pressed={o.value === value} onclick={() => onchange(o.value)}>{o.text}</button>
  {/each}
</div>

<style>
  .segmented {
    display: inline-flex;
    padding: 3px;
    border-radius: 9px;
    background: var(--card);
    flex: none;
  }
  button {
    border: 0;
    background: none;
    padding: 4px 11px;
    min-height: 28px;
    border-radius: 6px;
    font-size: 13px;
    font-weight: 600;
    color: var(--secondary);
    cursor: pointer;
    white-space: nowrap;
    transition:
      background-color 0.2s var(--ease-out),
      color 0.2s var(--ease-out);
  }
  button:hover {
    color: var(--content);
  }
  button[aria-pressed='true'] {
    background: var(--papaya);
    color: var(--navy);
  }
  @media (pointer: coarse) {
    button {
      min-height: 36px;
    }
  }
</style>
