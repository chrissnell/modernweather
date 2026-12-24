<script lang="ts">
  import { STALE_AFTER_MS, station } from '../lib/station.svelte';
  import { battery } from '../lib/rules';
  import { age, dateTime } from '../lib/time';
  import { format } from '../lib/units';
  import { num, readingTime, value } from '../lib/values';

  // live: a reading in the last five minutes over an open stream; stale: an older one, or
  // the stream is reconnecting; silent: nothing heard yet.
  const readingAt = $derived(readingTime(station.primary) ?? readingTime(station.snow) ?? readingTime(station.air));
  const ago = $derived(readingAt === undefined ? undefined : station.now - readingAt);
  const state = $derived(
    readingAt === undefined ? 'silent' : station.connected && (ago ?? Infinity) < STALE_AFTER_MS ? 'live' : 'stale'
  );
  const volts = $derived(value(station.primary, 'station_battery_voltage'));
  const health = $derived(battery(num(station.primary, 'station_battery_voltage')));
</script>

<header class="header">
  <h1 class="name">{station.site?.title ?? ''}</h1>
  <p class="live" data-state={state} title={readingAt ? `Last reading ${dateTime(readingAt, station.timeZone)}` : undefined}>
    <span class="dot" aria-hidden="true"></span>
    {#if state === 'live'}
      Live <span class="ago">{age(ago ?? 0)} ago</span>
    {:else if state === 'stale'}
      {station.connected ? 'Last reading' : 'Reconnecting'} <span class="ago">{age(ago ?? 0)} ago</span>
    {:else}
      Waiting for the station
    {/if}
  </p>
  {#if health}
    <p class="battery secondary">
      Station battery <span class="volts">{format(volts.v, volts.unit, 1)}</span>
      <span class="health" data-health={health.health}>{health.word}</span>
    </p>
  {/if}
</header>

<style>
  /* The age stays in plain case: "12 s ago", not "12S AGO". */
  .ago {
    font-weight: 400;
    letter-spacing: 0;
    text-transform: none;
    color: var(--secondary);
  }
  .header {
    display: flex;
    align-items: center;
    gap: 8px 24px;
    flex-wrap: wrap;
    min-height: 48px;
    padding: 8px var(--gutter);
    /* Same width as the page below, so the name and battery line up with its edges. */
    max-width: 1680px;
    margin: 0 auto;
  }
  .name {
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0.14em;
    text-transform: uppercase;
  }
  .live {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.12em;
    text-transform: uppercase;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--live);
  }
  [data-state='live'] .dot {
    animation: pulse 2s var(--ease-out) infinite;
  }
  [data-state='stale'] .dot,
  [data-state='silent'] .dot {
    background: var(--secondary);
  }
  [data-state='stale'],
  [data-state='silent'] {
    color: var(--secondary);
  }
  @keyframes pulse {
    0% {
      box-shadow: 0 0 0 0 rgb(255 90 95 / 0.55);
    }
    100% {
      box-shadow: 0 0 0 8px rgb(255 90 95 / 0);
    }
  }
  .battery {
    margin-left: auto;
    font-size: 12px;
  }
  .volts {
    color: var(--content);
  }
  .health {
    font-weight: 600;
  }
  [data-health='good'] {
    color: var(--good);
  }
  [data-health='fair'] {
    color: var(--fair);
  }
  [data-health='bad'] {
    color: var(--bad);
  }
</style>
