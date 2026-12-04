<script lang="ts">
  import { toasts } from './toast.svelte';
  import StatusMark from './StatusMark.svelte';
</script>

<div class="toaster" aria-live="polite">
  {#each toasts.items as t (t.id)}
    <div class="toast" role={t.tone === 'danger' ? 'alert' : 'status'}>
      <StatusMark tone={t.tone} size={11} />
      <span>{t.message}</span>
      <button class="x" type="button" aria-label="Dismiss" onclick={() => toasts.dismiss(t.id)}>
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" aria-hidden="true"><path d="M18 6 6 18M6 6l12 12" /></svg>
      </button>
    </div>
  {/each}
</div>

<style>
  .toaster {
    position: fixed;
    right: var(--space-5);
    bottom: var(--space-5);
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    z-index: 50;
    max-width: min(420px, calc(100vw - 32px));
  }
  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 8px 10px 14px;
    background: var(--ink);
    color: var(--bg);
    border-radius: 8px;
    box-shadow: var(--overlay-shadow);
    font-weight: 500;
    animation: in 200ms var(--ease);
  }
  .toast span {
    flex: 1;
  }
  .x {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border: 0;
    background: transparent;
    color: inherit;
    opacity: 0.7;
    border-radius: 4px;
    cursor: pointer;
  }
  .x:hover {
    opacity: 1;
  }
  @keyframes in {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }
</style>
