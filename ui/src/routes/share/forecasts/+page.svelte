<!--
  Forecasts & alerts, with the vendor as a detail of the settings rather than the feature's
  name. Freshness (a forecast that is three hours old) is not a failure; the server's notes
  say so separately from the state.
-->
<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, share as copy } from '$lib/copy';
  import { Field, Notice, PageHeader, Section, Status, Switch, toast } from '$lib/ui';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import ServiceState from '../ServiceState.svelte';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import { stream } from '$lib/sse/stream.svelte';

  const view = $derived(config.forecasts);

  let enabled = $state(false);
  let clientId = $state('');
  let clientSecret = $state('');
  let endpoint = $state('');
  let refresh = $state('');
  let chosen = $state<Record<string, boolean>>({});
  let loadedFor = $state<string | null>(null);

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);

  $effect(() => {
    if (!config.value) void config.load();
  });

  $effect(() => {
    if (!view || loadedFor === `${config.generation}`) return;
    enabled = view.enabled;
    clientId = view.client_id ?? '';
    endpoint = view.api_endpoint ?? '';
    refresh = view.refresh_interval_seconds?.toString() ?? '';
    clientSecret = '';
    chosen = Object.fromEntries(view.stations.map((k) => [k, true]));
    loadedFor = `${config.generation}`;
  });

  const parts = $derived(stream.components.filter((c) => c.id.startsWith('aeris:')));
  const component = $derived(parts[0]);

  function build(): Schemas['ForecastsInput'] {
    return {
      enabled,
      client_id: clientId === '' ? null : clientId,
      client_secret: clientSecret === '' ? null : clientSecret,
      api_endpoint: endpoint === '' ? null : endpoint,
      refresh_interval_seconds: refresh === '' ? null : Number(refresh),
      stations: Object.entries(chosen)
        .filter(([, on]) => on)
        .map(([k]) => k)
    };
  }

  async function propose(e?: SubmitEvent) {
    e?.preventDefault();
    failure = null;
    preview = null;
    try {
      preview = previewSentence(
        await previewChange({ change: 'put_forecasts', forecasts: build() })
      );
    } catch (e) {
      failure = asFailure(e);
    }
  }

  async function save() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(await api.PUT('/api/v1/forecasts', { body: build() }));
      saves.accept(applied);
      await config.refresh();
      preview = null;
      toast('Saved.', 'success');
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }

  const err = (p: string) => failure?.fields.get(p);
</script>

<svelte:head><title>{copy.forecasts.title} · ModernWeather</title></svelte:head>

<PageHeader
  title={copy.forecasts.title}
  description={copy.forecasts.blurb}
  back={{ href: '/share', label: copy.upload.back }}
>
  {#snippet status()}
    {#if component}
      <StatusBadge badge={component.badge} state={component.state} sentence={component.sentence} />
    {:else}
      <Status tone="neutral" label={common.off} />
    {/if}
  {/snippet}
</PageHeader>

<ServiceState {parts} />

<form class="form" onsubmit={propose} novalidate>
  <Section title={copy.upload.globalSection}>
    <div class="fields">
      <Field copy={copy.fields.fetchEnabled}>
        {#snippet children({ id, describedBy })}
          <Switch {id} {describedBy} checked={enabled} onchange={(n) => (enabled = n)} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.clientId} error={err('client_id')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            class="w-md"
            bind:value={clientId}
            aria-describedby={describedBy}
            aria-invalid={invalid}
            autocomplete="off"
          />
        {/snippet}
      </Field>

      <Field
        copy={copy.fields.clientSecret}
        note={view?.client_secret.is_set ? copy.forecasts.secretStored : undefined}
        error={err('client_secret')}
      >
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            class="w-md"
            type="password"
            bind:value={clientSecret}
            aria-describedby={describedBy}
            aria-invalid={invalid}
            autocomplete="off"
          />
        {/snippet}
      </Field>

      <Field
        copy={copy.fields.refreshInterval}
        error={err('refresh_interval_seconds')}
      >
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            class="w-xs"
            type="number"
            min="1"
            value={refresh}
            oninput={(e) => (refresh = e.currentTarget.value)}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>

      <Field copy={copy.fields.forecastEndpoint} error={err('api_endpoint')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            type="url"
            bind:value={endpoint}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
    </div>
  </Section>

  <Section title={copy.forecasts.stationsSection}>
    {#if config.stations.length === 0}
      <p class="muted">{copy.forecasts.noStations} <a href="/stations/new">{copy.upload.addStation}</a></p>
    {:else}
      <fieldset class="choice">
        <legend class="muted hint">{copy.forecasts.stationsHint}</legend>
        {#each config.stations as s (s.key)}
          <label class="check">
            <input
              type="checkbox"
              checked={chosen[s.key] ?? false}
              onchange={(e) => (chosen = { ...chosen, [s.key]: e.currentTarget.checked })}
            />
            {s.name}
          </label>
        {/each}
      </fieldset>
    {/if}
  </Section>

  {#if failure}
    <FailureNotice {failure} shown={["api_endpoint", "client_id", "client_secret", "refresh_interval_seconds"]} />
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
  .fields {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }
  .choice {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .hint {
    padding: 0;
    font-size: var(--text-sm);
    margin-bottom: var(--space-1);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
    cursor: pointer;
    min-height: 24px;
  }
</style>
