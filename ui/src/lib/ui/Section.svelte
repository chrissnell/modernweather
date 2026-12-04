<!--
  A page section: small uppercase heading on an ink rule, optional actions at the right.
  Structure comes from the rule and the space above it, not from a box.
-->
<script lang="ts">
  import type { Snippet } from 'svelte';
  interface Props {
    title: string;
    count?: number | string | null;
    actions?: Snippet;
    children: Snippet;
    id?: string;
  }
  let { title, count = null, actions, children, id }: Props = $props();
</script>

<section class="section" {id} aria-labelledby={id ? `${id}-h` : undefined}>
  <header>
    <h2 id={id ? `${id}-h` : undefined}>
      {title}{#if count !== null && count !== undefined}<span class="count">{count}</span>{/if}
    </h2>
    {#if actions}<div class="acts">{@render actions()}</div>{/if}
  </header>
  <div class="body">{@render children()}</div>
</section>

<style>
  .section + :global(.section) {
    margin-top: var(--space-7);
  }
  header {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: var(--space-4);
    min-height: 30px;
    padding-bottom: var(--space-2);
    border-bottom: 1px solid var(--rule-strong);
    margin-bottom: var(--space-4);
  }
  h2 {
    font-size: var(--text-sm);
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    color: var(--ink);
  }
  .count {
    margin-left: 8px;
    color: var(--ink-3);
    font-weight: 600;
  }
  .acts {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
