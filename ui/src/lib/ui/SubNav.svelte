<!-- Tabs between a thing's sub-pages, as links so each has its own address. -->
<script lang="ts">
  import { page } from '$app/state';
  let { items }: { items: { href: string; label: string }[] } = $props();
  const current = $derived(page.url.pathname);
</script>

<nav class="subnav" aria-label="Sections of this page">
  {#each items as item (item.href)}
    <a href={item.href} aria-current={current === item.href ? 'page' : undefined}>{item.label}</a>
  {/each}
</nav>

<style>
  .subnav {
    display: flex;
    gap: var(--space-5);
    border-bottom: 1px solid var(--rule);
    margin-bottom: var(--space-6);
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
  }
  a {
    padding: var(--space-2) 0 10px;
    color: var(--ink-2);
    font-weight: 600;
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
    white-space: nowrap;
  }
  a:hover {
    color: var(--ink);
    text-decoration: none;
  }
  a[aria-current='page'] {
    color: var(--ink);
    border-bottom-color: var(--ink);
  }
</style>
