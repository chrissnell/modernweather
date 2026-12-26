<script lang="ts">
  import { timestampMs } from '@bufbuild/protobuf/wkt';
  import type { Alert } from '../gen/data_v2_pb';
  import { MAX_SHOWN, SECTIONS, levelIcon, shortTime, sourceLine, timingLine, type AlertTimes } from '../lib/alerts';
  import { station } from '../lib/station.svelte';

  let showAll = $state(false);
  const alerts = $derived(station.alerts);
  const shown = $derived(showAll ? alerts : alerts.slice(0, MAX_SHOWN));
  const tz = $derived(station.timeZone);

  const times = (a: Alert): AlertTimes => ({
    beginsAt: a.beginsAt ? timestampMs(a.beginsAt) : undefined,
    expiresAt: a.expiresAt ? timestampMs(a.expiresAt) : undefined,
    issuedAt: a.issuedAt ? timestampMs(a.issuedAt) : undefined,
    office: a.office
  });

  const paragraphs = (text: string) => text.split('\n\n').filter((p) => p.trim());
</script>

{#if alerts.length > 0}
  <section class="alerts" aria-label="Weather alerts">
    {#each shown as a (a.id)}
      {const t = $derived(times(a))}
      <details class="alert" data-level={a.level}>
        <summary>
          <svg class="icon" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
            {#if levelIcon(a.level) === 'triangle'}
              <path d="M12 3.5 2.5 20h19L12 3.5z" /><path d="M12 10v4.5" /><path d="M12 17.5h.01" />
            {:else}
              <circle cx="12" cy="12" r="9" /><path d="M12 11v5" /><path d="M12 8h.01" />
            {/if}
          </svg>
          <b>{a.name}</b>
          <span class="when">{shortTime(t, station.now, tz)}</span>
          <span class="more">Details</span>
          <svg class="chevron" viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg>
        </summary>
        <div class="body">
          <p class="timing">{timingLine(t, station.now, tz)}</p>
          <p class="source secondary">{sourceLine(t, station.now, tz)}</p>
          {#if SECTIONS.some(([k]) => a.sections?.[k])}
            <dl>
              {#each SECTIONS as [key, label] (key)}
                {#if a.sections?.[key]}
                  <dt>{label}</dt>
                  <dd>
                    {#each paragraphs(a.sections[key] ?? '') as p, i (i)}<p>{p}</p>{/each}
                  </dd>
                {/if}
              {/each}
            </dl>
          {:else if a.summary}
            {#each paragraphs(a.summary) as p, i (i)}<p class="summary">{p}</p>{/each}
          {/if}
          {#if a.fullText}
            <details class="full">
              <summary>Full text from the National Weather Service</summary>
              <pre>{a.fullText}</pre>
            </details>
          {/if}
        </div>
      </details>
    {/each}
    {#if alerts.length > MAX_SHOWN}
      <button type="button" class="toggle" onclick={() => (showAll = !showAll)}>
        {showAll ? 'Show fewer alerts' : `${alerts.length - MAX_SHOWN} more ${alerts.length - MAX_SHOWN === 1 ? 'alert' : 'alerts'}`}
      </button>
    {/if}
  </section>
{/if}

<style>
  .alerts {
    display: grid;
    gap: 8px;
  }
  .alert {
    --tone: var(--wind);
    /* Transparent, so the tint alone marks the alert; high-contrast modes still draw an edge. */
    border: 1px solid transparent;
    border-radius: var(--radius);
    /* For browsers without color-mix(). */
    background: var(--card);
    background: color-mix(in srgb, var(--tone) 12%, transparent);
  }
  [data-level='warning'] {
    --tone: var(--live);
  }
  [data-level='watch'] {
    --tone: var(--sun);
  }
  summary {
    display: flex;
    align-items: center;
    gap: 6px 12px;
    flex-wrap: wrap;
    padding: 9px 16px;
    min-height: 44px;
    cursor: pointer;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  .icon,
  .chevron {
    fill: none;
    stroke: var(--tone);
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
    flex: none;
  }
  .chevron {
    stroke: var(--secondary);
    transition: rotate 0.2s var(--ease-out);
  }
  details[open] > summary .chevron {
    rotate: 90deg;
  }
  .when {
    color: var(--secondary);
  }
  .more {
    margin-left: auto;
    font-size: 13px;
    color: var(--secondary);
  }
  .body {
    padding: 0 16px 14px 46px;
    display: grid;
    gap: 8px;
    max-width: 80ch;
    color: var(--body);
  }
  .timing {
    font-weight: 600;
    color: var(--content);
  }
  .source {
    font-size: 13px;
  }
  dl {
    display: grid;
    gap: 4px 0;
  }
  dt {
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--secondary);
    margin-top: 6px;
  }
  dd p + p,
  .summary + .summary {
    margin-top: 6px;
  }
  .full summary {
    padding: 4px 0;
    min-height: 0;
    color: var(--wind);
    font-size: 13px;
  }
  pre {
    white-space: pre-wrap;
    font: 12px/1.5 ui-monospace, 'SF Mono', Menlo, monospace;
    color: var(--body);
    max-height: 360px;
    overflow: auto;
  }
  .toggle {
    justify-self: start;
    border: 0;
    background: none;
    color: var(--wind);
    padding: 4px 0;
    cursor: pointer;
    font-size: 13px;
    font-weight: 600;
  }
  @media (max-width: 640px) {
    .body {
      padding-left: 16px;
    }
    .more {
      display: none;
    }
  }
  @media (prefers-contrast: more) {
    .alert {
      border-color: color-mix(in srgb, var(--tone) 55%, transparent);
    }
  }
</style>
