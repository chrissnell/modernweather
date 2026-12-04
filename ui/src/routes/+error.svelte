<!--
  Every client-side failure lands here. Usually the daemon restarted while the browser was
  fetching the next page (adding or removing a station or website restarts everything),
  so that case reads as "reconnecting", not as a broken machine.
-->
<script lang="ts">
  import { page } from '$app/state';
  import { common } from '$lib/copy';

  // A refused or aborted fetch is a connection problem; anything else is a real fault.
  const offline = $derived(
    page.status === 0 ||
      page.status >= 500 ||
      /fetch|load|network|refused/i.test(page.error?.message ?? '')
  );
</script>

<svelte:head><title>{offline ? common.offline : 'Something went wrong'} · ModernWeather</title></svelte:head>

<div class="err">
  <h1>{offline ? common.offline : 'Something went wrong'}</h1>
  {#if offline}
    <p>If you just saved a change, ModernWeather is restarting. Try again in a moment.</p>
  {:else}
    <p>{page.error?.message ?? 'No further detail.'}</p>
  {/if}
  <div class="actions">
    <button class="btn btn-primary" type="button" onclick={() => location.reload()}>
      {common.retry}
    </button>
    <a class="btn" href="/">Overview</a>
  </div>
</div>

<style>
  .err {
    max-width: 34rem;
  }
  p {
    margin: var(--space-2) 0 var(--space-5);
    color: var(--ink-2);
  }
</style>
