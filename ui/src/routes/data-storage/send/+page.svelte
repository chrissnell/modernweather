<!--
  Send to another RemoteWeather. A backlog of unsent readings is not a failure: it is the
  link doing its job while the peer is away, so the useful figure is how long that can last.
  Peer-reported figures are labelled as such wherever they appear (W7 D-40).
-->
<script lang="ts">
  import { common, storage as copy } from '$lib/copy';
  import { bytes, duration, stamp } from '$lib/format';
  import { config } from '$lib/live/config.svelte';
  import { fleet } from '$lib/live/fleet.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { Empty, Meter, Notice, PageHeader, Section } from '$lib/ui';

  $effect(() => {
    void config.load();
    void fleet.load();
  });

  const spool = $derived(fleet.spool);
  const uplinks = $derived(stream.components.filter((c) => c.id.startsWith('uplink:')));

  /** The ceiling advisory, from the comparison the server already made. */
  const advisory = $derived.by(() => {
    if (!spool) return null;
    const ceiling = bytes(spool.ceiling_bytes);
    const lag = duration(spool.max_lag_seconds);
    if (spool.ceiling_covers_max_lag === undefined || spool.ceiling_covers_max_lag === null) {
      return null;
    }
    if (spool.ceiling_covers_max_lag) return copy.send.ceilingAdvisoryOk(ceiling, lag);
    return copy.send.ceilingAdvisory(
      ceiling,
      lag,
      bytes(spool.needed_for_max_lag_bytes ?? 0)
    );
  });

  const peerReported = $derived(
    fleet.peers
      .filter(
        (p) =>
          p.peer_reported_depth_envelopes !== undefined &&
          p.peer_reported_depth_envelopes !== null
      )
      .map((p) => ({ name: p.name, depth: p.peer_reported_depth_envelopes as number }))
  );
</script>

<svelte:head><title>{copy.send.title} · RemoteWeather</title></svelte:head>

<PageHeader
  title={copy.send.title}
  description={copy.send.blurb}
  back={{ href: '/data-storage', label: copy.index.title }}
/>

<div class="top">
{#if uplinks.length === 0}
  <Empty title={copy.send.notSending.heading} body={copy.send.notSending.body} />
{:else}
  <ul class="parts">
    {#each uplinks as c (c.id)}
      <li>
        <span class="name">{c.display.qualifier ?? c.display.name}</span>
        <div class="detail">
          <StatusBadge badge={c.badge} state={c.state} sentence={c.sentence} />
          {#each c.notes as note (note)}
            <p class="dim">{note}</p>
          {/each}
          {#if c.last_error}
            <details>
              <summary>{common.details}</summary>
              <pre>{c.last_error}</pre>
            </details>
          {/if}
        </div>
      </li>
    {/each}
  </ul>
{/if}
</div>

{#if fleet.absent}
  <p class="muted">{copy.send.nothingToReport}</p>
{:else if spool}
  <Section title={copy.send.unsent}>
    <div class="unsent">
      <!-- Measured against the ceiling: a bare byte count says nothing about room left. -->
      <Meter value={spool.depth_bytes} max={spool.ceiling_bytes} label={copy.send.unsent} />
      <p class="figure">
        {#if spool.depth_envelopes !== undefined && spool.depth_envelopes !== null && spool.depth_envelopes > 0}
          {copy.send.unsentWaiting(spool.depth_envelopes, bytes(spool.depth_bytes))}
        {:else if spool.depth_bytes > 0}
          {copy.send.unsentBytes(bytes(spool.depth_bytes))}
        {:else}
          {copy.send.unsentNone}
        {/if}
      </p>
      <p class="muted">
        {#if spool.time_remaining_seconds !== undefined && spool.time_remaining_seconds !== null}
          {copy.send.timeRemaining(duration(spool.time_remaining_seconds))}
        {:else}
          {copy.send.timeRemainingUnknown}
        {/if}
      </p>

      {#if advisory}
        {#if spool.ceiling_covers_max_lag === false}
          <Notice tone="warning" role="status"><p>{advisory}</p></Notice>
        {:else}
          <p class="muted">{advisory}</p>
        {/if}
      {/if}

      <dl class="facts">
        <dt>{copy.send.lastDelivery}</dt>
        <dd>{spool.last_delivery ? stamp(spool.last_delivery) : common.never}</dd>
        <dt>{copy.fields.spoolCeiling.label}</dt>
        <dd>{bytes(spool.ceiling_bytes)}</dd>
        <dt>{copy.fields.spoolMaxLag.label}</dt>
        <dd>{duration(spool.max_lag_seconds)}</dd>
      </dl>
    </div>
  </Section>

  <Section title={copy.send.peerReported}>
    {#if peerReported.length === 0}
      <p class="muted">{copy.send.peerReportedNone}</p>
    {:else}
      <dl class="facts">
        {#each peerReported as p (p.name)}
          <dt>{p.name}</dt>
          <dd>{copy.send.peerReportedDepth(p.depth)}</dd>
        {/each}
      </dl>
    {/if}
    <p class="dim note">{copy.send.peerReportedNote}</p>
  </Section>
{/if}

<style>
  .parts {
    list-style: none;
    margin: 0;
    padding: 0;
    max-width: 880px;
    border-top: 1px solid var(--rule);
  }
  .parts li {
    display: grid;
    grid-template-columns: 14rem minmax(0, 1fr);
    gap: var(--space-4);
    padding: var(--space-3) 0;
    border-bottom: 1px solid var(--rule);
  }
  .name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .detail {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  details summary {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--link);
    cursor: pointer;
  }
  pre {
    margin: var(--space-2) 0 0;
    padding: var(--space-3);
    overflow-x: auto;
    font-family: var(--font-mono);
    font-size: 12px;
    background: var(--bg-sunk);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }
  .top {
    margin-bottom: var(--space-7);
  }
  .unsent {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    max-width: var(--form-max);
  }
  .figure {
    font-weight: 600;
  }
  .unsent .facts {
    margin-top: var(--space-2);
  }
  .note {
    margin-top: var(--space-3);
  }
  @media (max-width: 720px) {
    .parts li {
      grid-template-columns: 1fr;
      gap: 4px;
    }
  }
</style>
