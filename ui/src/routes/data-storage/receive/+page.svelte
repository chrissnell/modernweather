<!--
  Receive from another ModernWeather. Outstanding enrolment codes come first: each one is a
  door open right now, and leaving enrolment open is the mistake to make visible (W7 D-33).
  The log and the outstanding list come from the same rows, so they cannot disagree.
-->
<script lang="ts">
  import { common, storage as copy } from '$lib/copy';
  import { ago, stamp } from '$lib/format';
  import { config } from '$lib/live/config.svelte';
  import { fleet } from '$lib/live/fleet.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { Empty, PageHeader, Section, Status } from '$lib/ui';

  $effect(() => {
    void config.load();
    void fleet.load();
  });

  const ingress = $derived(stream.components.filter((c) => c.id.startsWith('ingest:')));
  const enrolment = $derived(fleet.enrolment);
  const outstanding = $derived(enrolment?.outstanding ?? []);
  const listener = $derived(config.listener);
</script>

<svelte:head><title>{copy.receive.title} · ModernWeather</title></svelte:head>

<PageHeader
  title={copy.receive.title}
  description={copy.receive.blurb}
  back={{ href: '/data-storage', label: copy.index.title }}
/>

<div class="top">
  {#if ingress.length === 0}
    <p class="muted">{copy.receive.notAccepting}</p>
  {:else}
    {#each ingress as c (c.id)}
      <div class="detail">
        <StatusBadge badge={c.badge} state={c.state} sentence={c.sentence} />
        {#if c.last_error}
          <details>
            <summary>{common.details}</summary>
            <pre>{c.last_error}</pre>
          </details>
        {/if}
      </div>
    {/each}
  {/if}
  {#if listener}
    <dl class="facts">
      <dt>{copy.fields.listenPort.label}</dt>
      <dd>{listener.grpc_port}<span class="dim hint">{copy.fields.listenPort.hint}</span></dd>
    </dl>
  {/if}
</div>

<Section title={copy.receive.sections.enrolment}>
  {#if fleet.absent || !enrolment}
    <p class="muted">{copy.receive.notCollector}</p>
  {:else}
    <div class="state">
      {#if outstanding.length > 0}
        <Status tone="warning" label={copy.receive.open} sentence={copy.receive.enrolmentOpen(outstanding.length)} />
      {:else}
        <Status tone="success" label={copy.receive.closed} sentence={copy.receive.enrolmentNone} />
      {/if}
    </div>

    {#if outstanding.length > 0}
      <div class="scroll">
        <table class="table">
          <thead>
            <tr>
              <th>{copy.receive.enrolmentColumns.peer}</th>
              <th>{copy.receive.enrolmentColumns.issued}</th>
              <th>{copy.receive.enrolmentColumns.expires}</th>
            </tr>
          </thead>
          <tbody>
            {#each outstanding as token (token.id)}
              <tr>
                <td>{token.peer_name}</td>
                <td>{stamp(token.issued_at)}</td>
                <td>{ago(token.expires_at, stream.now)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}

    <h3>{copy.receive.enrolmentLog}</h3>
    {#if enrolment.log.length === 0}
      <p class="muted">{copy.receive.enrolmentLogEmpty}</p>
    {:else}
      <div class="scroll">
        <table class="table">
          <thead>
            <tr>
              <th>{copy.receive.enrolmentLogColumns.when}</th>
              <th>{copy.receive.enrolmentLogColumns.peer}</th>
              <th>{copy.receive.enrolmentLogColumns.outcome}</th>
            </tr>
          </thead>
          <tbody>
            {#each enrolment.log as token (token.id)}
              <tr>
                <td>{stamp(token.issued_at)}</td>
                <td>{token.peer_name}</td>
                <td>
                  {#if token.state === 'used'}
                    <Status tone="success" label={copy.receive.outcomes.used} />
                    {#if token.consumed_at}<span class="sub">{stamp(token.consumed_at)}</span>{/if}
                  {:else if token.state === 'expired'}
                    <Status tone="neutral" label={copy.receive.outcomes.expired} />
                  {:else}
                    <Status tone="warning" label={copy.receive.outcomes.open} />
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
    <p class="dim note">{copy.receive.unavailable}</p>
  {/if}
</Section>

<Section title={copy.receive.sections.peers} count={fleet.peers.length || null}>
  {#if fleet.peers.length === 0}
    <Empty title={copy.receive.noPeers.heading} body={copy.receive.noPeers.body} />
  {:else}
    <div class="scroll">
      <table class="table">
        <thead>
          <tr>
            <th>{copy.receive.peerColumns.name}</th>
            <th>{copy.receive.peerColumns.stations}</th>
            <th>{copy.receive.peerColumns.lastSeen}</th>
            <th class="num">{copy.receive.peerColumns.depth}</th>
          </tr>
        </thead>
        <tbody>
          {#each fleet.peers as peer (peer.node_id)}
            <tr>
              <td>{peer.name}</td>
              <td>
                {#if peer.stations.length === 0}
                  <span class="dim">{common.none}</span>
                {:else}
                  {peer.stations.map((k) => config.station(k)?.name ?? k).join(', ')}
                {/if}
              </td>
              <td>{peer.last_seen ? ago(peer.last_seen, stream.now) : common.never}</td>
              <td class="num">
                {#if peer.peer_reported_depth_envelopes !== undefined && peer.peer_reported_depth_envelopes !== null}
                  {peer.peer_reported_depth_envelopes}
                {:else}
                  <span class="dim">{copy.send.peerReportedNone}</span>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p class="dim note">{copy.send.peerReportedNote}</p>
  {/if}
</Section>

<style>
  .top {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    max-width: 880px;
    margin-bottom: var(--space-7);
  }
  .detail {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .hint {
    display: block;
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
  .state {
    margin-bottom: var(--space-4);
  }
  h3 {
    margin: var(--space-6) 0 var(--space-2);
    font-size: var(--text-md);
  }
  .sub {
    display: block;
    font-size: var(--text-sm);
    color: var(--ink-3);
  }
  .note {
    margin-top: var(--space-3);
  }
</style>
