<!--
  What happened after a save: catching up -> live (fades after 3 s), or still waiting /
  failed with Undo. Saving applies immediately; this reports progress, not a queue.
-->
<script lang="ts">
  import { home } from '$lib/copy';
  import { saves, blockedSentence } from '$lib/live/save.svelte';
  import { Notice, Spinner, toast } from '$lib/ui';

  let reverting = $state(false);
  const phase = $derived(saves.phase);

  // Keyed on the kind string: the phase itself changes every tick.
  const kind = $derived(phase.kind);
  $effect(() => {
    if (kind !== 'live') return;
    const t = setTimeout(() => saves.clear(), 3_000);
    return () => clearTimeout(t);
  });

  async function undo() {
    reverting = true;
    const failure = await saves.revert();
    reverting = false;
    toast(failure ? home.apply.undoFailed : home.apply.undone, failure ? 'danger' : 'success');
  }
</script>

{#if phase.kind === 'catching_up'}
  <div class="bar" aria-live="polite">
    <Spinner size={14} />
    {home.apply.savedCatchingUp(phase.remaining)}
  </div>
{:else if phase.kind === 'live'}
  <Notice tone="success" role="status" title={home.apply.savedAndLive} />
{:else if phase.kind === 'not_yet'}
  <Notice tone="warning" role="status" title={home.apply.savedNotYet}>
    <p>{blockedSentence(phase.blocked)} {home.apply.savedNotYetSuffix}</p>
    {#snippet actions()}
      <a class="btn btn-sm" href="/system/diagnostics">{home.apply.whatsWrong}</a>
    {/snippet}
  </Notice>
{:else if phase.kind === 'failed'}
  <Notice tone="danger" role="alert" title={home.apply.savedButFailed}>
    <p>{phase.failed[0]?.last_error ?? phase.failed[0]?.sentence}</p>
    {#if phase.failed.length > 1}
      <details>
        <summary>All {phase.failed.length}</summary>
        <ul>
          {#each phase.failed as c (c.id)}
            <li>{c.display.name}: {c.last_error ?? c.sentence}</li>
          {/each}
        </ul>
      </details>
    {/if}
    {#snippet actions()}
      {#if !saves.reverted}
        <button class="btn btn-sm" type="button" onclick={undo} disabled={reverting}>{home.apply.undo}</button>
      {/if}
    {/snippet}
  </Notice>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg-sunk);
    color: var(--ink-2);
  }
  summary {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--link);
    cursor: pointer;
    margin-top: var(--space-1);
  }
  ul {
    margin: var(--space-1) 0 0;
    padding-left: 1.2rem;
  }
</style>
