<script lang="ts">
  let { value, max, label }: { value: number; max: number; label: string } = $props();
  const pct = $derived(max > 0 ? Math.min(100, Math.max(0, (value / max) * 100)) : 0);
  const tone = $derived(pct >= 80 ? 'bad' : pct >= 50 ? 'warn' : 'ok');
</script>

<div class="meter" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={max} aria-valuenow={value}>
  <div class="fill {tone}" style:width="{pct}%"></div>
</div>

<style>
  .meter {
    height: 8px;
    border-radius: 4px;
    background: var(--bg-hover);
    overflow: hidden;
    max-width: 28rem;
  }
  .fill {
    height: 100%;
    border-radius: 4px;
    transition: width 300ms var(--ease);
  }
  .ok {
    background: var(--ok);
  }
  .warn {
    background: var(--warn);
  }
  .bad {
    background: var(--bad);
  }
</style>
