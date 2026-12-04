<!-- An inline message on a tinted ground: problem, warning, info or success. -->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import StatusMark from './StatusMark.svelte';
  interface Props {
    tone?: 'danger' | 'warning' | 'info' | 'success' | 'neutral';
    title?: string | null;
    children?: Snippet;
    actions?: Snippet;
    role?: 'alert' | 'status' | null;
  }
  let { tone = 'neutral', title = null, children, actions, role = null }: Props = $props();
</script>

<div class="notice t-{tone}" {role}>
  <span class="mk"><StatusMark {tone} size={12} /></span>
  <div class="text">
    {#if title}<p class="title">{title}</p>{/if}
    {#if children}<div class="body">{@render children()}</div>{/if}
  </div>
  {#if actions}<div class="actions">{@render actions()}</div>{/if}
</div>

<style>
  .notice {
    display: grid;
    grid-template-columns: auto 1fr auto;
    gap: var(--space-3);
    align-items: start;
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius);
    background: var(--bg-sunk);
    border: 1px solid var(--rule);
  }
  .t-danger {
    background: var(--bad-soft);
    border-color: color-mix(in srgb, var(--bad) 30%, transparent);
  }
  .t-warning {
    background: var(--warn-soft);
    border-color: color-mix(in srgb, var(--warn) 30%, transparent);
  }
  .t-info {
    background: var(--wait-soft);
    border-color: color-mix(in srgb, var(--wait) 25%, transparent);
  }
  .t-success {
    background: var(--ok-soft);
    border-color: color-mix(in srgb, var(--ok) 30%, transparent);
  }
  .mk {
    display: flex;
    height: 1.5em;
    align-items: center;
  }
  .title {
    font-weight: 650;
  }
  .body {
    color: var(--ink-2);
  }
  .body :global(p + p) {
    margin-top: var(--space-1);
  }
  .actions {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
  @media (max-width: 720px) {
    .notice {
      grid-template-columns: auto 1fr;
    }
    .actions {
      grid-column: 2;
      flex-wrap: wrap;
    }
  }
</style>
