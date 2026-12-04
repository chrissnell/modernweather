<script lang="ts">
  import type { Snippet } from 'svelte';
  let { title, body = null, action }: { title: string; body?: string | null; action?: Snippet } = $props();
</script>

<div class="empty">
  <p class="title">{title}</p>
  {#if body}<p class="body">{body}</p>{/if}
  {#if action}<div class="act">{@render action()}</div>{/if}
</div>

<style>
  .empty {
    padding: var(--space-6) 0;
    max-width: 52ch;
  }
  .title {
    font-weight: 650;
    font-size: var(--text-lg);
  }
  .body {
    margin-top: var(--space-1);
    color: var(--ink-2);
  }
  .act {
    margin-top: var(--space-4);
  }
</style>
