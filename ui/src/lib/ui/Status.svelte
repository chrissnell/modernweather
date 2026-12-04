<!-- A state: its mark and its word (never colour alone), optionally the sentence. -->
<script lang="ts">
  import StatusMark from './StatusMark.svelte';
  import Spinner from './Spinner.svelte';

  interface Props {
    tone: string;
    label: string;
    sentence?: string | null;
    busy?: boolean;
  }
  let { tone, label, sentence = null, busy = false }: Props = $props();
</script>

<span class="status">
  <span class="word t-{tone}">
    {#if busy}<Spinner size={12} />{:else}<StatusMark {tone} />{/if}
    {label}
  </span>
  {#if sentence}<span class="sentence">{sentence}</span>{/if}
</span>

<style>
  .status {
    display: inline-flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .word {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-weight: 600;
    white-space: nowrap;
  }
  .t-success {
    color: var(--ok);
  }
  .t-info {
    color: var(--wait);
  }
  .t-warning {
    color: var(--warn-ink);
  }
  .t-danger {
    color: var(--bad);
  }
  .t-neutral {
    color: var(--ink-2);
  }
  .sentence {
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
</style>
