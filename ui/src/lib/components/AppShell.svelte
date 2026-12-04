<!--
  The shell: grey sidebar in setup order (each section shows its state when it needs
  attention), the live-connection indicator, the theme choice, a "Go to" page finder (⌘K),
  and a drawer for the same navigation on a phone.
-->
<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import type { Snippet } from 'svelte';
  import { appName, nav, systemNav, statusCopy } from '$lib/copy';
  import { stream } from '$lib/sse/stream.svelte';
  import { secondsUntil } from '$lib/sse/machine';
  import { session } from '$lib/live/session.svelte';
  import { allPages } from '$lib/pages';
  import { StatusMark, Toaster } from '$lib/ui';

  interface Props {
    children: Snippet;
    banner?: Snippet;
  }
  let { children, banner }: Props = $props();

  // ---- theme: "match my system" is a real third state, not an alias for light or dark.
  const STORAGE_KEY = 'theme';
  type Theme = 'system' | 'light' | 'dark';
  function storedTheme(): Theme {
    try {
      const v = localStorage.getItem(STORAGE_KEY);
      return v === 'light' || v === 'dark' ? v : 'system';
    } catch {
      return 'system';
    }
  }
  let theme = $state<Theme>(storedTheme());
  function setTheme(next: Theme) {
    theme = next;
    try {
      if (next === 'system') localStorage.removeItem(STORAGE_KEY);
      else localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // Storage refused: the choice still holds for this visit.
    }
    if (next === 'system') document.documentElement.removeAttribute('data-theme');
    else document.documentElement.setAttribute('data-theme', next);
  }

  // ---- per-section state, worst first.
  function sectionState(section: string): { tone: string; label: string } | null {
    const mine =
      section === 'home'
        ? stream.components
        : stream.components.filter((c) => c.display.section === section);
    const bad = mine.filter((c) => c.badge.tone === 'danger').length;
    const warn = mine.filter((c) => c.badge.tone === 'warning').length;
    const wait = mine.filter((c) => c.badge.tone === 'info').length;
    if (section === 'home') {
      const n = bad + warn;
      return n > 0 ? { tone: bad ? 'danger' : 'warning', label: n === 1 ? '1 problem' : `${n} problems` } : null;
    }
    if (bad) return { tone: 'danger', label: bad === 1 ? 'Stopped' : `${bad} stopped` };
    if (warn) {
      const worst = mine.find((c) => c.badge.tone === 'warning');
      return { tone: 'warning', label: warn === 1 && worst ? worst.badge.label : `${warn} need a look` };
    }
    if (wait) return { tone: 'info', label: `${wait} waiting` };
    return null;
  }

  // Settings and detail pages are one column: header, tabs, notices and sections share a
  // right edge with the form instead of each stopping at its own width.
  const narrow = $derived(
    /^\/(stations\/[^/]+|data-storage\/[^/]+|share\/[^/]+|website\/[^/]+|system\/(administrator|advanced|machine))(\/|$)/.test(
      page.url.pathname
    )
  );

  const activeHref = $derived.by(() => {
    const path = page.url.pathname;
    const all = [...nav, ...systemNav];
    const match = all
      .filter((n) => n.href !== '/' && (path === n.href || path.startsWith(n.href + '/')))
      .sort((a, b) => b.href.length - a.href.length)[0];
    if (match) return match.href;
    if (path === '/system') return '/system';
    return path === '/' ? '/' : '';
  });

  const retrySeconds = $derived(secondsUntil(stream.state.retryAt, stream.now));
  const phase = $derived(stream.state.phase);

  // ---- phone drawer
  let drawer: HTMLDialogElement | undefined = $state();
  function openDrawer() {
    drawer?.showModal();
  }
  $effect(() => {
    void page.url.pathname;
    drawer?.close();
    finder?.close();
  });

  // ---- page finder
  let finder: HTMLDialogElement | undefined = $state();
  let query = $state('');
  let cursor = $state(0);
  const matches = $derived(
    allPages.filter((p) => p.label.toLowerCase().includes(query.trim().toLowerCase())).slice(0, 10)
  );
  function openFinder() {
    query = '';
    cursor = 0;
    finder?.showModal();
  }
  function choose(href: string) {
    finder?.close();
    void goto(href);
  }
  function finderKeys(e: KeyboardEvent) {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      cursor = Math.min(cursor + 1, matches.length - 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      cursor = Math.max(cursor - 1, 0);
    } else if (e.key === 'Enter' && matches[cursor]) {
      e.preventDefault();
      choose(matches[cursor].href);
    }
  }
  function onkeydown(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if (finder?.open) finder.close();
      else openFinder();
    }
  }
</script>

<svelte:window {onkeydown} />

{#snippet navList()}
  <nav aria-label="Sections">
    <ul>
      {#each nav as item (item.href)}
        {@const st = sectionState(item.section)}
        <li>
          <a href={item.href} aria-current={activeHref === item.href ? 'page' : undefined}>
            <span>{item.label}</span>
            {#if st}
              <span class="state t-{st.tone}"><StatusMark tone={st.tone} size={8} />{st.label}</span>
            {/if}
          </a>
        </li>
      {/each}
    </ul>
    <p class="group"><a href="/system" class:on={activeHref === '/system'}>System</a></p>
    <ul>
      {#each systemNav as item (item.href)}
        <li>
          <a href={item.href} aria-current={activeHref === item.href ? 'page' : undefined}>
            <span>{item.label}</span>
          </a>
        </li>
      {/each}
    </ul>
  </nav>
{/snippet}

{#snippet foot()}
  <div class="foot">
    <div class="live" role="status" aria-label="Connection">
      {#if phase === 'live'}
        <StatusMark tone="success" size={9} />{statusCopy.stream.live}
      {:else if phase === 'backfilling' || phase === 'connecting'}
        <StatusMark tone="neutral" size={9} />{statusCopy.stream.connecting}
      {:else if phase === 'reconnecting'}
        <StatusMark tone="warning" size={9} />{statusCopy.stream.reconnecting(retrySeconds)}
      {:else}
        <StatusMark tone="danger" size={9} />{statusCopy.stream.disconnected}
        <button class="btn btn-quiet btn-sm" type="button" onclick={() => stream.retryNow()}>
          {statusCopy.stream.retry}
        </button>
      {/if}
    </div>
    <label class="theme">
      <span class="visually-hidden">Theme</span>
      <select value={theme} onchange={(e) => setTheme(e.currentTarget.value as Theme)}>
        <option value="system">Match my system</option>
        <option value="light">Light</option>
        <option value="dark">Dark</option>
      </select>
    </label>
    {#if session.username}
      <p class="who">Signed in as <a href="/system/administrator">{session.username}</a></p>
    {/if}
  </div>
{/snippet}

<div class="shell">
  <aside class="side">
    <div class="brand"><a href="/">{appName}</a></div>
    <button class="find" type="button" onclick={openFinder}>
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
      <span>Go to a page</span>
      <kbd>⌘K</kbd>
    </button>
    {@render navList()}
    {@render foot()}
  </aside>

  <div class="main">
    <header class="topbar">
      <button class="menu" type="button" aria-label="Open menu" onclick={openDrawer}>
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M4 6h16M4 12h16M4 18h16" /></svg>
      </button>
      <a class="brand-sm" href="/">{appName}</a>
      {#if sectionState('home')}
        {@const st = sectionState('home')!}
        <a class="state t-{st.tone}" href="/"><StatusMark tone={st.tone} size={8} />{st.label}</a>
      {/if}
    </header>
    {#if banner}<div class="banner">{@render banner()}</div>{/if}
    <main id="content" class:narrow>{@render children()}</main>
  </div>
</div>

<dialog class="drawer" bind:this={drawer} onclick={(e) => e.target === drawer && drawer?.close()}>
  <div class="drawer-inner">
    <div class="drawer-head">
      <span class="brand">{appName}</span>
      <button class="menu" type="button" aria-label="Close menu" onclick={() => drawer?.close()}>
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M18 6 6 18M6 6l12 12" /></svg>
      </button>
    </div>
    {@render navList()}
    {@render foot()}
  </div>
</dialog>

<dialog class="finder" bind:this={finder} onclick={(e) => e.target === finder && finder?.close()}>
  <div class="finder-inner">
    <input
      type="search"
      placeholder="Go to a page…"
      aria-label="Page name"
      bind:value={query}
      oninput={() => (cursor = 0)}
      onkeydown={finderKeys}
    />
    {#if matches.length === 0}
      <p class="none">No page by that name.</p>
    {:else}
      <ul role="listbox" aria-label="Pages">
        {#each matches as m, i (m.href)}
          <li role="option" aria-selected={i === cursor}>
            <button type="button" class:cur={i === cursor} onmouseenter={() => (cursor = i)} onclick={() => choose(m.href)}>{m.label}</button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</dialog>

<Toaster />

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar-w) minmax(0, 1fr);
    min-height: 100vh;
    /* The sidebar's ground runs the full height of a long page. */
    background: linear-gradient(to right, var(--bg-side) var(--sidebar-w), var(--bg) var(--sidebar-w));
  }

  .side {
    position: sticky;
    top: 0;
    height: 100vh;
    overflow-y: auto;
    background: var(--bg-side);
    border-right: 1px solid var(--rule);
    display: flex;
    flex-direction: column;
    padding: var(--space-5) var(--space-3) var(--space-4);
  }

  .brand {
    padding: 0 var(--space-3);
    font-weight: 750;
    font-size: var(--text-lg);
    letter-spacing: -0.01em;
  }
  .brand a {
    color: var(--ink);
  }
  .brand a:hover {
    text-decoration: none;
  }

  .find {
    margin: var(--space-4) 0 var(--space-4);
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 34px;
    padding: 0 var(--space-3);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--ink-3);
    font: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
    text-align: left;
  }
  .find span {
    flex: 1;
  }
  .find:hover {
    border-color: var(--field-border);
    color: var(--ink-2);
  }
  kbd {
    font: inherit;
    font-size: 11px;
    color: var(--ink-3);
    border: 1px solid var(--rule);
    border-radius: 4px;
    padding: 0 4px;
  }

  nav ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  nav li a {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    height: 34px;
    padding: 0 var(--space-3);
    border-radius: var(--radius);
    color: var(--ink-2);
    font-weight: 550;
  }
  nav li a:hover {
    background: var(--bg-hover);
    color: var(--ink);
    text-decoration: none;
  }
  nav li a[aria-current='page'] {
    background: var(--bg);
    color: var(--ink);
    font-weight: 650;
    box-shadow: 0 0 0 1px var(--rule);
  }
  .group {
    margin: var(--space-5) 0 var(--space-1);
    padding: 0 var(--space-3);
  }
  .group a {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--ink-3);
  }
  .group a.on,
  .group a:hover {
    color: var(--ink);
    text-decoration: none;
  }

  .state {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
  }
  .t-danger {
    color: var(--bad);
  }
  .t-warning {
    color: var(--warn-ink);
  }
  .t-info {
    color: var(--wait);
  }

  .foot {
    margin-top: auto;
    padding: var(--space-5) var(--space-3) 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .live {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 30px;
  }
  .theme select {
    height: 30px;
    font-size: var(--text-sm);
    background-color: var(--bg);
  }
  .who {
    color: var(--ink-3);
  }

  .main {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .topbar {
    display: none;
  }
  .banner {
    padding: var(--space-4) var(--space-7) 0;
    max-width: calc(var(--content-max) + 2 * var(--space-7));
  }
  main {
    padding: var(--space-6) var(--space-7) var(--space-8);
    max-width: calc(var(--content-max) + 2 * var(--space-7));
    width: 100%;
  }
  main.narrow {
    max-width: calc(var(--form-max) + 2 * var(--space-7));
  }

  .menu {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border: 0;
    background: transparent;
    color: var(--ink);
    border-radius: var(--radius);
    cursor: pointer;
  }

  /* drawer + finder are native dialogs */
  dialog {
    border: 0;
    padding: 0;
    color: var(--ink);
    background: var(--bg);
  }
  dialog::backdrop {
    background: rgba(17, 20, 24, 0.4);
  }
  .drawer {
    margin: 0;
    height: 100vh;
    max-height: 100vh;
    width: min(300px, 86vw);
    background: var(--bg-side);
  }
  .drawer-inner {
    min-height: 100%;
    display: flex;
    flex-direction: column;
    padding: var(--space-2) var(--space-3) var(--space-4);
  }
  .drawer-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: var(--space-3);
  }
  .drawer nav li a {
    height: 44px;
  }

  .finder {
    margin-top: 12vh;
    width: min(520px, calc(100vw - 32px));
    border-radius: 10px;
    border: 1px solid var(--rule);
    box-shadow: var(--overlay-shadow);
  }
  .finder-inner {
    padding: var(--space-3);
  }
  .finder input {
    height: 44px;
    font-size: var(--text-lg);
  }
  .finder ul {
    list-style: none;
    margin: var(--space-2) 0 0;
    padding: 0;
  }
  .finder li button {
    width: 100%;
    text-align: left;
    border: 0;
    background: transparent;
    font: inherit;
    color: var(--ink);
    padding: 10px var(--space-3);
    border-radius: var(--radius);
    cursor: pointer;
  }
  .finder li button.cur {
    background: var(--accent-soft);
  }
  .none {
    padding: var(--space-3);
    color: var(--ink-2);
  }

  @media (max-width: 900px) {
    .shell {
      grid-template-columns: minmax(0, 1fr);
      background: var(--bg);
    }
    .side {
      display: none;
    }
    .topbar {
      display: flex;
      align-items: center;
      gap: var(--space-2);
      height: 56px;
      padding: 0 var(--space-2);
      border-bottom: 1px solid var(--rule);
      background: var(--bg-side);
      position: sticky;
      top: 0;
      z-index: 10;
    }
    .brand-sm {
      font-weight: 750;
      color: var(--ink);
      flex: 1;
    }
    .topbar .state {
      padding-right: var(--space-3);
    }
    main {
      padding: var(--space-5) var(--space-4) var(--space-7);
    }
    .banner {
      padding: var(--space-3) var(--space-4) 0;
    }
  }
</style>
