<!--
  Diagnostics: everything running, with Run now and Restart.
  No stop button on purpose: turning something off is a setting on the page that owns it,
  so no running state exists that the configuration does not describe. One table with a
  tbody per group, so every group's columns line up.
-->
<script lang="ts">
  import { api, asFailure, unwrap } from '$lib/api/client';
  import { common, nav, system as copy } from '$lib/copy';
  import { stamp } from '$lib/format';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import ScheduleLine from '$lib/components/ScheduleLine.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { Dialog, PageHeader, Spinner, Status, toast } from '$lib/ui';

  let busy = $state<string | null>(null);
  // Two pieces of state: the dialog clears `open` on close, the target survives it.
  let restartOpen = $state(false);
  let restartTarget = $state<string | null>(null);

  async function runNow(id: string) {
    busy = id;
    try {
      unwrap(
        await api.POST('/api/v1/runtime/components/{id}/run-now', { params: { path: { id } } })
      );
      toast('Started.', 'success');
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    } finally {
      busy = null;
    }
  }

  async function restart(id: string) {
    restartOpen = false;
    busy = id;
    try {
      unwrap(
        await api.POST('/api/v1/runtime/components/{id}/restart', { params: { path: { id } } })
      );
      toast('Restarting.', 'success');
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    } finally {
      busy = null;
    }
  }

  /** Grouped by the navigation section that owns each item, in navigation order. */
  const groups = $derived(
    nav
      .map((item) => ({
        label: item.label,
        items: stream.components.filter((c) => c.display.section === item.section)
      }))
      .filter((group) => group.items.length > 0)
  );

  /** `OnDemand` gets no schedule sentence (§0.4) -- it is a button. */
  function runnable(kind: string): boolean {
    return kind === 'every' || kind === 'calendar' || kind === 'on_demand';
  }

  /** The server's sentence, unless it only repeats the status word. */
  function detail(sentence: string | undefined, label: string): string | null {
    if (!sentence) return null;
    const bare = sentence
      .replace(/[.…]+$/u, '')
      .trim()
      .toLowerCase();
    return bare === label.trim().toLowerCase() ? null : sentence;
  }
</script>

<svelte:head><title>{copy.diagnostics.title} · ModernWeather</title></svelte:head>

<PageHeader title={copy.diagnostics.title} description={copy.diagnostics.blurb} />

{#if stream.components.length === 0}
  <p class="loading muted"><Spinner /> {common.loading}</p>
{:else}
  <div class="scroll">
    <table class="table">
      <thead>
        <tr>
          <th class="c-what">{copy.diagnostics.columns.what}</th>
          <th class="c-status">{copy.diagnostics.columns.status}</th>
          <th class="c-sched">{copy.diagnostics.columns.schedule}</th>
          <th class="c-last">{copy.diagnostics.columns.lastRun}</th>
          <th class="c-acts end"><span class="visually-hidden">Actions</span></th>
        </tr>
      </thead>
      {#each groups as group (group.label)}
        <tbody>
          <tr>
            <th class="group" colspan="5" scope="colgroup">{group.label}</th>
          </tr>
          {#each group.items as c (c.id)}
            {@const extra = detail(c.sentence, c.badge.label)}
            <tr>
              <td>
                <a class="rowlink" href={c.display.href}>{c.display.name}</a>
                {#if c.display.qualifier}<span class="dim"> {c.display.qualifier}</span>{/if}
                {#if c.pending}
                  <span class="pending"><Status tone="info" label="Catching up" /></span>
                {/if}
                {#if extra}<p class="note">{extra}</p>{/if}
                {#each c.notes as note (note)}
                  <p class="note">{note}</p>
                {/each}
                {#if c.last_error}<p class="note err">{c.last_error}</p>{/if}
              </td>
              <td><StatusBadge badge={c.badge} state={c.state} /></td>
              <td><ScheduleLine schedule={c.schedule} now={stream.now} /></td>
              <td class="last">{c.schedule.last_run ? stamp(c.schedule.last_run) : common.never}</td>
              <td class="end">
                <div class="acts">
                  {#if runnable(c.schedule.kind)}
                    <button
                      class="btn btn-sm"
                      type="button"
                      onclick={() => runNow(c.id)}
                      disabled={busy === c.id}
                    >
                      {copy.diagnostics.runNow}
                    </button>
                  {/if}
                  <!-- One dialog for the table: it is modal, so only one can be open. -->
                  <button
                    class="btn btn-sm"
                    type="button"
                    onclick={() => {
                      restartTarget = c.id;
                      restartOpen = true;
                    }}
                    disabled={busy === c.id}
                  >
                    {copy.diagnostics.restart}
                  </button>
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      {/each}
    </table>
  </div>
{/if}

<p class="dim foot">{copy.diagnostics.noStopNote}</p>

<Dialog role="alertdialog" bind:open={restartOpen} title={copy.diagnostics.restartTitle}>
  {#if restartTarget}
    {@const target = stream.components.find((c) => c.id === restartTarget)}
    {#if target}
      <p>
        <strong>{target.display.name}{target.display.qualifier
            ? ` (${target.display.qualifier})`
            : ''}</strong>
      </p>
    {/if}
  {/if}
  <p>{copy.diagnostics.restartBody}</p>
  {#snippet actions()}
    <button class="btn" type="button" onclick={() => (restartOpen = false)}>{common.cancel}</button>
    <button
      class="btn btn-primary"
      type="button"
      onclick={() => restartTarget && restart(restartTarget)}
    >
      {copy.diagnostics.restart}
    </button>
  {/snippet}
</Dialog>

<style>
  .loading {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  /* Fixed layout: column widths come from the header, never from cell content, so a run
     that changes a timestamp or status word does not resize every column. The name column
     takes what the others leave. */
  .table {
    min-width: 760px;
    table-layout: fixed;
  }
  .c-status {
    width: 10rem;
  }
  .c-sched {
    width: 26%;
  }
  .c-last {
    width: 11rem;
  }
  .c-acts {
    width: 12rem;
  }
  td {
    font-variant-numeric: tabular-nums;
  }
  .group {
    padding-top: var(--space-5);
    font-size: var(--text-sm);
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    color: var(--ink);
    border-bottom: 1px solid var(--rule-strong);
  }
  tbody:first-of-type .group {
    padding-top: var(--space-3);
  }
  .pending {
    display: inline-flex;
    margin-left: var(--space-2);
    font-size: var(--text-sm);
  }
  .note {
    margin-top: 2px;
    font-size: var(--text-sm);
    color: var(--ink-2);
    max-width: 58ch;
    overflow-wrap: anywhere;
  }
  .note.err {
    color: var(--bad);
  }
  .last {
    white-space: nowrap;
    color: var(--ink-2);
  }
  .acts {
    display: inline-flex;
    gap: var(--space-2);
  }
  .foot {
    margin-top: var(--space-4);
  }
</style>
