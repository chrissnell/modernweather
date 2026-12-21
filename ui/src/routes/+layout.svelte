<!--
  The shell, the route guard and the one live connection's lifecycle.

  Three things happen here and nowhere else, each because doing it per page would mean
  doing it twenty-six times and getting it wrong once:

  * **the guard.** An unclaimed instance can only reach `/setup` and an unauthenticated
    one only `/sign-in` (§7.1). Decided before the application renders, so there is no
    flash of an admin screen behind a sign-in form (§8.8).
  * **the stream.** One `EventSource` for the whole application (§5.1), opened once here.
  * **the banner.** §2.4's reconciliation report follows the operator off the page they
    saved on, because the thing it reports on takes seconds and they will have navigated.
-->
<script lang="ts">
  import '../app.css';
  import { Notice, Spinner } from '$lib/ui';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import AppShell from '$lib/components/AppShell.svelte';
  import ApplyBannerReport from '$lib/fragments/ApplyBanner.svelte';
  import { session } from '$lib/live/session.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import type { Channel } from '$lib/sse/wire';
  import { auth, common } from '$lib/copy';
  import type { Snippet } from 'svelte';

  let { children }: { children: Snippet } = $props();

  const UNGUARDED = ['/setup', '/sign-in'];

  let ready = $state(false);

  $effect(() => {
    session.load().then(() => (ready = true));
    // `started` is cleared with the stream it tracks, so a teardown and a fresh mount
    // open a connection again rather than calling `setChannels` on a dead one.
    return () => {
      stream.stop();
      started = false;
    };
  });

  // The guard, as an effect on the session rather than a `load` function: SPA mode has no
  // server to redirect from, and the answer changes while the application is open (a
  // session revoked from another browser must land here within one request).
  $effect(() => {
    if (!ready) return;
    const path = page.url.pathname;
    if (!session.claimed && path !== '/setup') {
      goto('/setup', { replaceState: true });
      return;
    }
    if (session.claimed && !session.authenticated && !UNGUARDED.includes(path)) {
      goto('/sign-in', { replaceState: true });
      return;
    }
    if (session.claimed && session.authenticated && UNGUARDED.includes(path)) {
      goto('/', { replaceState: true });
    }
  });

  // The stream is only useful once there is a session to authorise it, and §5.6's channel
  // set depends on the page: `components` everywhere, `readings` where a reading is shown,
  // `logs` only on the activity view, `traffic` only on the traffic view -- which is what keeps the log channel's volume off
  // every other page's connection.
  // Deliberately not `$state`: this must not make the effect below re-run.
  let started = false;

  $effect(() => {
    if (!session.authenticated) return;
    const path = page.url.pathname;
    const channels: Channel[] = ['components'];
    if (path === '/' || path.startsWith('/stations')) channels.push('readings');
    if (path === '/system/activity') channels.push('logs');
    if (path === '/system/traffic') channels.push('traffic');
    // `started` rather than reading the connection's phase. This effect used to gate on
    // `stream.state.phase === 'connecting' && !stream.streamId`: `state` is `$state`, so
    // the effect re-ran on every transition, while `streamId` is a plain field and could
    // not gate anything. When the first attempt failed -- a restarting daemon, which this
    // app treats as routine -- the retry opened a socket and the effect then opened a
    // second one on top of it. §5.1 is one connection.
    if (!started) {
      started = true;
      stream.start(channels);
    } else {
      void stream.setChannels(channels);
    }
  });

  const guarded = $derived(!UNGUARDED.includes(page.url.pathname));
</script>

{#if !ready}
  <div class="boot">
    <Spinner size={18} />
    <span>{common.loading}</span>
  </div>
{:else if session.error}
  <div class="plain">
    <div class="offline">
      <Notice tone="danger" role="alert" title={common.offline}>
        <p>{common.offlineHint}</p>
        <p class="dim">{session.error.summary}</p>
      </Notice>
    </div>
  </div>
{:else if !guarded}
  <div class="plain">
    {@render children()}
  </div>
{:else if session.authenticated}
  <AppShell>
    {#snippet banner()}
      <ApplyBannerReport />
    {/snippet}
    {@render children()}
  </AppShell>
{:else}
  <div class="boot">
    <Spinner size={18} />
    <span>{auth.signIn.sessionExpired}</span>
  </div>
{/if}

<style>
  .boot {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-3);
    min-height: 60vh;
    color: var(--ink-2);
    padding: var(--space-4);
  }
  .plain {
    min-height: 100vh;
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding: 12vh var(--space-4) var(--space-7);
    background: var(--bg-side);
  }
  .offline {
    width: min(560px, 100%);
  }
</style>
