<!--
  One drawn mark per tone, identical at every size: dot (running), diamond (waiting),
  half-filled circle (limited / retrying), square (stopped), ring (off). Shape carries the
  state as well as colour, so it survives colour blindness and greyscale.
-->
<script lang="ts">
  type Tone = 'success' | 'info' | 'warning' | 'danger' | 'neutral' | string;
  let { tone, size = 10 }: { tone: Tone; size?: number } = $props();
</script>

<svg class="mark t-{tone}" width={size} height={size} viewBox="0 0 10 10" aria-hidden="true">
  {#if tone === 'success'}
    <circle cx="5" cy="5" r="4.5" fill="currentColor" />
  {:else if tone === 'info'}
    <path d="M5 0.5 9.5 5 5 9.5 0.5 5Z" fill="currentColor" />
  {:else if tone === 'warning'}
    <circle cx="5" cy="5" r="3.75" fill="none" stroke="currentColor" stroke-width="1.5" />
    <path d="M5 1.25a3.75 3.75 0 0 1 0 7.5Z" fill="currentColor" />
  {:else if tone === 'danger'}
    <rect x="1" y="1" width="8" height="8" rx="1" fill="currentColor" />
  {:else}
    <circle cx="5" cy="5" r="3.75" fill="none" stroke="currentColor" stroke-width="1.5" />
  {/if}
</svg>

<style>
  .mark {
    flex: none;
    color: var(--off);
  }
  .t-success {
    color: var(--ok);
  }
  .t-info {
    color: var(--wait);
  }
  .t-warning {
    color: var(--warn);
  }
  .t-danger {
    color: var(--bad);
  }
</style>
