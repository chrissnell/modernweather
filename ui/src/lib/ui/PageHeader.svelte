<script lang="ts">
  import type { Snippet } from 'svelte';
  interface Props {
    title: string;
    description?: string | null;
    back?: { href: string; label: string } | null;
    status?: Snippet;
    actions?: Snippet;
  }
  let { title, description = null, back = null, status, actions }: Props = $props();
</script>

<header class="pagehead">
  {#if back}
    <a class="back" href={back.href}>
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m15 18-6-6 6-6" /></svg>
      {back.label}
    </a>
  {/if}
  <div class="row">
    <div class="text">
      <h1>{title}</h1>
      {#if status}<div class="status">{@render status()}</div>{/if}
      {#if description}<p class="desc">{description}</p>{/if}
    </div>
    {#if actions}<div class="actions">{@render actions()}</div>{/if}
  </div>
</header>

<style>
  .pagehead {
    margin-bottom: var(--space-6);
  }
  .back {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--ink-2);
    margin-bottom: var(--space-2);
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: var(--space-5);
    flex-wrap: wrap;
  }
  .text {
    min-width: 0;
    flex: 1 1 24rem;
  }
  .status {
    margin-top: var(--space-2);
  }
  .desc {
    margin-top: var(--space-2);
    color: var(--ink-2);
    max-width: 68ch;
  }
</style>
