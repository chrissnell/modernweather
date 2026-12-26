<script lang="ts">
  // Once the big temperature scrolls away, a slim bar keeps it and the sections in reach.
  // On phones the sections move to a tab bar at the thumb.
  import { station } from '../lib/station.svelte';
  import { format } from '../lib/units';
  import { value } from '../lib/values';

  const SECTIONS = [
    { id: 'now', text: 'Now' },
    { id: 'forecast', text: 'Forecast' },
    { id: 'charts', text: 'Charts' },
    { id: 'almanac', text: 'Records' }
  ];

  let pinned = $state(false);
  let current = $state('now');

  const temp = $derived(value(station.primary, 'out_temp'));

  $effect(() => {
    const now = document.getElementById('now');
    if (!now) return;
    const pin = new IntersectionObserver(([e]) => (pinned = !e!.isIntersecting && e!.boundingClientRect.top < 0), {
      rootMargin: '-120px 0px 0px 0px'
    });
    pin.observe(now);
    const seen = new IntersectionObserver(
      (entries) => {
        for (const e of entries) if (e.isIntersecting) current = e.target.id;
      },
      { rootMargin: '-40% 0px -55% 0px' }
    );
    for (const s of SECTIONS) {
      const el = document.getElementById(s.id);
      if (el) seen.observe(el);
    }
    return () => {
      pin.disconnect();
      seen.disconnect();
    };
  });
</script>

<div class={['bar', { 'pinned': pinned }]} aria-hidden={!pinned} inert={!pinned}>
  <span class="name">{station.site?.title ?? ''}</span>
  {#if temp.v !== undefined}<span class="temp">{format(temp.v, temp.unit, 0)}</span>{/if}
  <nav aria-label="Sections">
    {#each SECTIONS as s (s.id)}
      <a href="#{s.id}" aria-current={current === s.id ? 'location' : undefined}>{s.text}</a>
    {/each}
  </nav>
</div>

<nav class="tabs" aria-label="Sections">
  {#each SECTIONS as s (s.id)}
    <a href="#{s.id}" aria-current={current === s.id ? 'location' : undefined}>{s.text}</a>
  {/each}
</nav>

<style>
  .bar {
    position: fixed;
    inset: 0 0 auto;
    z-index: 10;
    display: flex;
    align-items: center;
    gap: 16px;
    height: 48px;
    /* Full-width background, with its contents lined up with the 1680px page below. */
    padding: 0 max(var(--gutter), calc((100% - 1680px) / 2 + var(--gutter)));
    background: rgb(0 48 73 / 0.92);
    backdrop-filter: blur(12px);
    border-bottom: 1px solid var(--hairline);
    translate: 0 -100%;
    transition: translate 0.25s var(--ease-out);
  }
  .bar.pinned {
    translate: 0 0;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .temp {
    font: 500 20px var(--slab);
  }
  .bar nav {
    margin-left: auto;
    display: flex;
    gap: 4px;
  }
  a {
    text-decoration: none;
    color: var(--secondary);
    font-size: 14px;
    font-weight: 600;
    padding: 6px 10px;
    border-radius: 8px;
  }
  a:hover {
    color: var(--content);
  }
  a[aria-current] {
    color: var(--content);
    background: var(--highlight);
  }
  .tabs {
    display: none;
  }
  @media (max-width: 640px) {
    .bar nav {
      display: none;
    }
    .tabs {
      position: fixed;
      inset: auto 0 0;
      z-index: 10;
      display: grid;
      grid-template-columns: repeat(4, 1fr);
      padding: 6px 8px calc(6px + env(safe-area-inset-bottom));
      background: rgb(0 48 73 / 0.94);
      backdrop-filter: blur(12px);
      border-top: 1px solid var(--hairline);
    }
    .tabs a {
      text-align: center;
      padding: 10px 4px;
      min-height: 44px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .bar {
      transition: none;
    }
  }
</style>
