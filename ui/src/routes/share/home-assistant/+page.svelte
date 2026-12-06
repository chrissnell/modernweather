<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { api, asFailure, unwrap, type ApiFailure, type Schemas } from '$lib/api/client';
  import { common, destinations, mqtt as copy } from '$lib/copy';
  import { Field, Notice, PageHeader, Section, Status, Switch, toast } from '$lib/ui';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import {
    emptyForm, fromView, intervalProblem, portAfterTlsChange, toInput, tone, type MqttForm
  } from '$lib/mqtt';

  const d = destinations.find((x) => x.service === 'mqtt')!;

  let form = $state<MqttForm>(emptyForm());
  // One-way value plus oninput keeps the form's numbers as text, as StationForm does:
  // `bind:value` on a number box gives a number or null.
  const text = (e: Event) => (e.currentTarget as HTMLInputElement).value;
  let loadedFor = $state<number | null>(null);
  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);
  let found = $state<string | null>(null);
  let notFound = $state(false);
  let testing = $state(false);
  let tested = $state<Schemas['MqttTestResult'] | null>(null);
  let light = $state<Schemas['MqttStatusView'] | null>(null);

  $effect(() => {
    if (!config.value) void config.load();
  });

  // Fill the form when the configuration arrives, not on every render, so typing is kept.
  $effect(() => {
    if (!config.value || loadedFor === config.generation) return;
    form = fromView(config.mqtt);
    loadedFor = config.generation;
    if (!config.mqtt) void findHomeAssistant();
  });

  // The light, every five seconds while the page is open.
  $effect(() => {
    const refresh = async () => {
      try {
        light = unwrap(await api.GET('/api/v1/mqtt/status'));
      } catch {
        light = null;
      }
    };
    void refresh();
    const timer = setInterval(refresh, 5000);
    return () => clearInterval(timer);
  });

  async function findHomeAssistant() {
    try {
      const answer = unwrap(await api.GET('/api/v1/mqtt/find-home-assistant'));
      if (answer.host && form.host === '') {
        form.host = answer.host;
        found = answer.host;
      } else if (!answer.host) {
        notFound = true;
      }
    } catch {
      // Not finding it is normal under Docker; the hint says what to type.
    }
  }

  async function test() {
    testing = true;
    tested = null;
    try {
      tested = unwrap(await api.POST('/api/v1/mqtt/test', { body: toInput(form) }));
    } catch (e) {
      failure = asFailure(e);
    } finally {
      testing = false;
    }
  }

  async function propose(e?: SubmitEvent) {
    e?.preventDefault();
    failure = null;
    preview = null;
    try {
      preview = previewSentence(await previewChange({ change: 'put_mqtt', mqtt: toInput(form) }));
    } catch (err) {
      failure = asFailure(err);
    }
  }

  async function save() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(await api.PUT('/api/v1/mqtt', { body: toInput(form) }));
      saves.accept(applied);
      await config.refresh();
      preview = null;
      toast('Saved.', 'success');
    } catch (err) {
      failure = asFailure(err);
    } finally {
      busy = false;
    }
  }

  function toggleStation(key: string, on: boolean) {
    form.stations = on ? [...form.stations, key] : form.stations.filter((k) => k !== key);
  }

  const err = (path: string) => failure?.fields.get(path);
</script>

<svelte:head><title>{d.label} · ModernWeather</title></svelte:head>

<PageHeader title={d.label} description={d.summary} back={{ href: '/share', label: copy.back }}>
  {#snippet status()}
    {#if light}
      <Status tone={tone(light.light)} label={light.light === 'off' ? common.off : light.sentence} />
    {/if}
  {/snippet}
</PageHeader>

{#if light && light.light !== 'off'}
  <Notice tone={tone(light.light) === 'success' ? 'neutral' : tone(light.light)} role="status">
    {light.sentence}
  </Notice>
{/if}

<form class="form" onsubmit={propose} novalidate>
  <Section title={d.label}>
    <div class="fields">
      <Field copy={copy.fields.enabled}>
        {#snippet children({ id, describedBy })}
          <Switch {id} {describedBy} checked={form.enabled} onchange={(next) => (form.enabled = next)} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.host} note={found ? copy.found(found) : notFound ? copy.notFound : undefined} error={err('host')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-md" bind:value={form.host} placeholder="homeassistant.local"
            aria-describedby={describedBy} aria-invalid={invalid} autocomplete="off" />
        {/snippet}
      </Field>

      <Field copy={copy.fields.tls}>
        {#snippet children({ id, describedBy })}
          <Switch {id} {describedBy} checked={form.tls}
            onchange={(next) => { form.tls = next; form.port = portAfterTlsChange(form.port, next); }} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.port} error={err('port')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-xs" type="number" inputmode="numeric" min="1" max="65535" value={form.port}
            oninput={(e) => (form.port = text(e))}
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.username} error={err('username')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-md" bind:value={form.username} autocomplete="off"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.password}
        note={config.mqtt?.password.is_set ? copy.passwordStored : undefined} error={err('password')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-md" type="password" bind:value={form.password} autocomplete="off"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>

      <div class="actions">
        <button type="button" class="btn btn-sm" onclick={test} disabled={testing || form.host.trim() === ''}>
          {copy.test}
        </button>
        {#if testing}
          <Status tone="info" label={copy.testing} busy />
        {:else if tested}
          <Status tone={tested.ok ? 'success' : 'danger'} label={tested.sentence} />
        {/if}
      </div>

      <Field copy={copy.fields.interval} error={err('interval_seconds') ?? intervalProblem(form.interval)}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-xs" type="number" inputmode="numeric" min="5" value={form.interval}
            oninput={(e) => (form.interval = text(e))}
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
    </div>
  </Section>

  <Section title={copy.stationsSection}>
    <label class="check">
      <input type="checkbox" bind:checked={form.allStations} /> {copy.allStations}
    </label>
    {#if !form.allStations}
      {#each config.stations as station (station.key)}
        <label class="check">
          <input type="checkbox" checked={form.stations.includes(station.key)}
            onchange={(e) => toggleStation(station.key, e.currentTarget.checked)} />
          {station.name}
        </label>
      {/each}
      {#if err('stations')}<p class="error" role="alert">{err('stations')}</p>{/if}
    {/if}
  </Section>

  <Section title={copy.advancedSection}>
    <div class="fields">
      <Field copy={copy.fields.staleAfter} error={err('stale_after_seconds')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-xs" type="number" inputmode="numeric" min="1" value={form.staleAfter}
            oninput={(e) => (form.staleAfter = text(e))}
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
      <Field copy={copy.fields.topicPrefix} error={err('topic_prefix')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-sm" bind:value={form.topicPrefix} placeholder="modernweather"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
      <Field copy={copy.fields.discoveryPrefix} error={err('discovery_prefix')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-sm" bind:value={form.discoveryPrefix} placeholder="homeassistant"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
    </div>
  </Section>

  {#if failure}
    <FailureNotice {failure} shown={['host', 'port', 'username', 'password', 'interval_seconds',
      'stale_after_seconds', 'topic_prefix', 'discovery_prefix', 'stations']} />
  {/if}

  {#if preview}
    <Notice tone="neutral" role="status">
      {preview}
      {#snippet actions()}
        <div class="actions">
          <button type="button" class="btn btn-primary" onclick={save} disabled={busy}>
            {busy ? common.saving : common.save}
          </button>
          <button type="button" class="btn" onclick={() => (preview = null)}>{common.cancel}</button>
        </div>
      {/snippet}
    </Notice>
  {:else}
    <div class="actions">
      <button type="submit" class="btn btn-primary" disabled={busy}>{common.save}</button>
    </div>
  {/if}
</form>

<style>
  .fields { display: flex; flex-direction: column; gap: var(--space-5); }
  .check { display: flex; gap: var(--space-2); align-items: center; margin-bottom: var(--space-2); }
  .error { color: var(--bad); font-size: var(--text-sm); }
</style>
