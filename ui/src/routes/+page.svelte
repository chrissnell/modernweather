<!--
  Overview: is anything broken, what is it holding up, and what are the stations reading.
  The problem and what it blocks sit side by side; then live readings; then storage,
  website and sharing at a glance. The getting-started checklist leads until it is done.
-->
<script lang="ts">
  import { home, stations as stationsCopy } from '$lib/copy';
  import { ago, compass, measure, shortAgo } from '$lib/format';
  import { config, summary } from '$lib/live/config.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { session } from '$lib/live/session.svelte';
  import { steps } from '$lib/live/firstrun';
  import { isStale } from '$lib/sse/machine';
  import FirstRunChecklist from '$lib/components/FirstRunChecklist.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { Empty, Section, StatusMark } from '$lib/ui';
  import type { Schemas } from '$lib/api/client';

  const DISMISS_KEY = 'mw-firstrun-dismissed';
  let dismissed = $state(false);

  $effect(() => {
    void config.load();
    void summary.load();
    try {
      dismissed = localStorage.getItem(DISMISS_KEY) === '1';
    } catch {
      dismissed = false;
    }
  });

  const checklist = $derived(
    steps({
      claimed: session.claimed,
      stations: config.stations,
      readingStationKeys: Object.keys(stream.readings),
      hasStorage: config.storage !== null,
      websites: config.websites,
      services: config.services
    })
  );

  const roots = $derived(summary.value?.root_causes ?? []);
  // In trouble but not a root cause (a station retrying an unreachable host): still a
  // problem, so the headline must not say all is well.
  const troubled = $derived(
    stream.components.filter(
      (c) =>
        (c.badge.tone === 'danger' || c.badge.tone === 'warning') &&
        !roots.some((r) => r.id === c.id)
    )
  );
  const problems = $derived(roots.length + troubled.length);

  type Tone = 'danger' | 'warning';
  const toneVar = (t: Tone) => (t === 'danger' ? 'bad' : 'warn');
  const titled = (c: Schemas['ComponentView']) =>
    c.display.qualifier ? `${c.display.qualifier} (${c.display.name})` : c.display.name;

  // Root causes and other troubled items share one layout: cause first, what waits beside it.
  const problemList = $derived([
    ...roots.map((r) => {
      const c = stream.components.find((x) => x.id === r.id);
      return {
        id: r.id,
        label: c?.badge.label ?? r.display,
        name: r.display,
        tone: (c?.badge.tone === 'warning' ? 'warning' : 'danger') as Tone,
        line: r.message,
        note: r.unaffected_note ?? null,
        detail: r.detail ?? null,
        href: c?.display.href ?? r.blocking[0]?.href ?? null,
        blocking: r.blocking
      };
    }),
    ...troubled.map((c) => ({
      id: c.id,
      label: c.badge.label,
      name: titled(c),
      tone: (c.badge.tone === 'warning' ? 'warning' : 'danger') as Tone,
      line: c.sentence,
      note: null,
      detail: c.last_error ?? null,
      href: c.display.href,
      blocking: [] as Schemas['RootCause']['blocking']
    }))
  ]);
  const stale = $derived(isStale(stream.state));

  function dismiss() {
    dismissed = true;
    try {
      localStorage.setItem(DISMISS_KEY, '1');
    } catch {
      // A preference, not data.
    }
  }

  function stationComponent(key: string) {
    return stream.components.find(
      (c) => c.display.section === 'stations' && c.id.endsWith(`:${key}`)
    );
  }

  function inSection(section: string): Schemas['ComponentView'][] {
    return stream.components.filter((c) => c.display.section === section);
  }

  const columns = [
    { section: 'storage', title: 'Storage', href: '/data-storage', empty: 'No weather database yet.' },
    { section: 'website', title: 'Website', href: '/website', empty: 'No website yet.' },
    { section: 'share', title: 'Sharing', href: '/share', empty: 'Not sharing with any service.' }
  ];
</script>

<svelte:head><title>Overview · ModernWeather</title></svelte:head>

<h1 class="title">
  {#if problems > 0}
    {home.attention.heading(problems)}
  {:else if config.stations.length === 0}
    {home.getStarted}
  {:else if stream.components.length > 0}
    {home.allWell.heading}
  {:else}
    {home.title}
  {/if}
</h1>

{#each problemList as p (p.id)}
  <section class="problem" class:solo={p.blocking.length === 0} style:--tone={`var(--${toneVar(p.tone)})`}
    style:--tone-ink={`var(--${toneVar(p.tone)}${p.tone === 'warning' ? '-ink' : ''})`} aria-label="Problem">
    <div class="cause">
      <p class="what"><StatusMark tone={p.tone} size={11} /> {p.label}</p>
      <h2>{home.attention.cause(p.name)}</h2>
      {#if p.line}<p class="line">{p.line}</p>{/if}
      {#if p.note}<p class="fine">{p.note}</p>{/if}
      {#if p.detail}
        <details>
          <summary>{home.attention.showError}</summary>
          <p class="detail">{p.detail}</p>
        </details>
      {/if}
      <div class="actions">
        {#if p.href}<a class="btn btn-primary" href={p.href}>{home.attention.fix}</a>{/if}
        <a class="btn" href="/system/diagnostics">{home.attention.details}</a>
      </div>
    </div>
    {#if p.blocking.length > 0}
      <div class="effect">
        <h3>{home.attention.because}<span class="n">{p.blocking.length}</span></h3>
        <ul>
          {#each p.blocking as b (b.href + b.display)}
            <li>
              <a href={b.href}>{b.display}</a>
              <span class="wait"><StatusMark tone="info" size={9} />Waiting</span>
            </li>
          {/each}
        </ul>
      </div>
    {/if}
  </section>
{/each}

<FirstRunChecklist steps={checklist} {dismissed} ondismiss={dismiss} />

<Section title={home.stations.heading} count={config.stations.length || null} id="stations">
  {#snippet actions()}
    <a class="btn btn-sm" href="/stations/new">{stationsCopy.list.addButton}</a>
  {/snippet}
  {#if config.stations.length === 0}
    <Empty title={stationsCopy.list.empty.heading} body={stationsCopy.list.empty.body}>
      {#snippet action()}
        <a class="btn btn-primary" href="/stations/new">{stationsCopy.list.empty.action}</a>
      {/snippet}
    </Empty>
  {:else}
    <div class="scroll">
      <table class="table" class:stale>
        <thead>
          <tr>
            <th>Station</th>
            <th>State</th>
            <th class="num">Temp</th>
            <th class="num">Humidity</th>
            <th>Wind</th>
            <th class="num">Pressure</th>
            <th class="num">Rain today</th>
            <th class="num">Last reading</th>
          </tr>
        </thead>
        <tbody>
          {#each config.stations as station (station.key)}
            {@const r = stream.readings[station.key]}
            {@const c = stationComponent(station.key)}
            <tr>
              <td>
                <a class="rowlink" href={`/stations/${station.key}`}>{station.name}</a>
                <span class="sub">{station.kind_display}</span>
              </td>
              <td>
                {#if c}
                  <StatusBadge badge={c.badge} state={c.state} />
                {:else if !station.collecting}
                  <span class="dim">Turned off</span>
                {:else}
                  <span class="dim">—</span>
                {/if}
              </td>
              {#if r}
                {#if r.snow_depth_in !== null && r.snow_depth_in !== undefined && r.temperature_f == null}
                  <td class="num" colspan="5">{measure(r.snow_depth_in, 'in', 1)} of snow</td>
                {:else}
                  <td class="num">{measure(r.temperature_f, '°F')}</td>
                  <td class="num">{measure(r.humidity_pct, '%', 0)}</td>
                  <td>
                    {measure(r.wind_speed_mph, 'mph', 0)}{#if r.wind_dir_degrees !== null && r.wind_dir_degrees !== undefined}
                      <span class="sub">from {compass(r.wind_dir_degrees)}</span>{/if}
                  </td>
                  <td class="num">{measure(r.barometer_inhg, 'inHg', 2)}</td>
                  <td class="num">{measure(r.rain_day_in, 'in', 2)}</td>
                {/if}
                <td class="num" title={ago(r.ts, stream.now)}>{shortAgo(r.ts, stream.now)}</td>
              {:else}
                <td colspan="6" class="dim">{home.stations.noReading}</td>
              {/if}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</Section>

<div class="three">
  {#each columns as col (col.section)}
    {@const items = inSection(col.section)}
    <Section title={col.title}>
      {#snippet actions()}
        <a class="more" href={col.href}>Configure</a>
      {/snippet}
      {#if items.length === 0}
        <p class="muted">{col.empty} <a href={col.href}>Set up</a></p>
      {:else}
        <ul class="items">
          {#each items as c (c.id)}
            <li>
              <a href={c.display.href}>
                {c.display.name}{#if c.display.qualifier}<span class="q"> · {c.display.qualifier}</span>{/if}
              </a>
              <StatusBadge badge={c.badge} state={c.state} />
            </li>
          {/each}
        </ul>
      {/if}
    </Section>
  {/each}
</div>

<style>
  .title {
    margin-bottom: var(--space-6);
  }

  .problem {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
    gap: var(--space-7);
    padding: var(--space-5) 0 var(--space-6);
    margin-bottom: var(--space-6);
    border-top: 2px solid var(--tone, var(--bad));
    border-bottom: 1px solid var(--rule);
  }
  .problem.solo {
    grid-template-columns: minmax(0, 1fr);
  }
  .problem + .problem {
    margin-top: calc(-1 * var(--space-6) + var(--space-5));
  }
  .what {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 650;
    color: var(--tone-ink, var(--bad));
    margin-bottom: var(--space-2);
  }
  .what::first-letter {
    text-transform: uppercase;
  }
  .cause h2 {
    font-size: var(--text-lg);
    line-height: 1.3;
    letter-spacing: -0.01em;
    max-width: 40ch;
  }
  .line {
    margin-top: var(--space-1);
    color: var(--ink-2);
  }
  details {
    margin-top: var(--space-3);
  }
  summary {
    cursor: pointer;
    color: var(--link);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .detail {
    margin-top: var(--space-2);
    color: var(--ink-2);
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .fine {
    margin-top: var(--space-3);
    color: var(--ok);
    font-weight: 550;
  }
  .cause .actions {
    margin-top: var(--space-5);
  }
  .effect {
    border-left: 1px solid var(--rule);
    padding-left: var(--space-6);
  }
  .effect h3 {
    font-size: var(--text-sm);
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    padding-bottom: var(--space-2);
    border-bottom: 1px solid var(--rule-strong);
  }
  .n {
    margin-left: 8px;
    color: var(--ink-3);
  }
  .effect ul,
  .items {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .effect li,
  .items li {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: var(--space-3);
    padding: 10px 0;
    border-bottom: 1px solid var(--rule);
  }
  .effect li a,
  .items li a {
    color: var(--ink);
    font-weight: 550;
  }
  .wait {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--wait);
    font-weight: 600;
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  .q {
    color: var(--ink-3);
    font-weight: 400;
  }

  .table.stale {
    opacity: 0.55;
  }

  .three {
    margin-top: var(--space-7);
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-6);
  }
  .three :global(.section + .section) {
    margin-top: 0;
  }
  .more {
    font-size: var(--text-sm);
    font-weight: 600;
  }

  @media (max-width: 1000px) {
    .problem {
      grid-template-columns: minmax(0, 1fr);
      gap: var(--space-5);
    }
    .effect {
      border-left: 0;
      padding-left: 0;
    }
    .three {
      grid-template-columns: 1fr;
      gap: var(--space-7);
    }
  }
</style>
