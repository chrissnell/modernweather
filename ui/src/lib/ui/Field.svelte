<!--
  Every form control goes through this: label, control, one-line hint, optional "More",
  and the error -- wired to aria-describedby / aria-invalid so they are announced.
-->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { FieldCopy } from '$lib/copy';

  interface Props {
    copy: FieldCopy;
    error?: string;
    /** Rendered after the hint: a unit, a current value, a consequence. */
    note?: string;
    /** Accepted for callers; the control's own `required` attribute does the work. */
    required?: boolean;
    children: Snippet<[{ id: string; describedBy: string; invalid: boolean }]>;
  }

  let { copy, error, note, children }: Props = $props();

  const id = $props.id();
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  const invalid = $derived(Boolean(error));
  const describedBy = $derived(invalid ? `${errorId} ${hintId}` : hintId);
</script>

<div class="field">
  <label for={id}>{copy.label}</label>
  {@render children({ id, describedBy, invalid })}
  {#if error}
    <p class="error" id={errorId} role="alert">{error}</p>
  {/if}
  {#if copy.hint || note}
    <p class="hint" id={hintId}>
      {copy.hint}{#if note}<span class="note">{note}</span>{/if}
    </p>
  {/if}
  {#if copy.more}
    <details class="more">
      <summary>More about this</summary>
      <p>{copy.more}</p>
    </details>
  {/if}
</div>

<style>
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  label {
    font-weight: 600;
  }
  .hint {
    font-size: var(--text-sm);
    color: var(--ink-2);
    max-width: 68ch;
  }
  .note {
    margin-left: 6px;
    color: var(--ink-3);
  }
  .error {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--bad);
  }
  .more summary {
    display: inline-flex;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--link);
    cursor: pointer;
    list-style: none;
  }
  .more summary::-webkit-details-marker {
    display: none;
  }
  .more summary::after {
    content: '';
    width: 6px;
    height: 6px;
    margin: 6px 0 0 6px;
    border-right: 1.5px solid currentColor;
    border-bottom: 1.5px solid currentColor;
    transform: rotate(45deg);
    transition: transform 150ms var(--ease);
  }
  .more[open] summary::after {
    transform: rotate(-135deg);
    margin-top: 9px;
  }
  .more p {
    margin-top: 6px;
    font-size: var(--text-sm);
    color: var(--ink-2);
    max-width: 68ch;
  }
</style>
