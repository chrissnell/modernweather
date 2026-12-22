<!--
  Website extras: the radar map's registration, and the JSON data API key. The radar's
  failure is a remote call's failure, so it is shown inline rather than as a save error.
-->
<script lang="ts">
  import { page } from '$app/state';
  import { untrack } from 'svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import { common, website as copy } from '$lib/copy';
  import { stamp } from '$lib/format';
  import { config } from '$lib/live/config.svelte';
  import { saves } from '$lib/live/save.svelte';
  import { Field, Notice, Section, Status, toast } from '$lib/ui';

  const id = $derived(Number(page.params.id));
  const site = $derived(config.website(id));

  let token = $state('');
  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);

  $effect(() => {
    if (!config.value) void config.load();
  });

  let apiKey = $state('');
  let keyLoadedFor = $state<string | null>(null);
  let keyBusy = $state(false);
  let keyFailure = $state<ApiFailure | null>(null);
  let copied = $state(false);
  let copyBlocked = $state(false);

  $effect(() => {
    const current = site;
    const key = `${id}:${config.generation}`;
    if (!current || untrack(() => keyLoadedFor) === key) return;
    apiKey = current.json_api_key ?? '';
    keyLoadedFor = key;
  });

  /** 32 URL-safe characters: 192 random bits. */
  function generateKey() {
    const bytes = crypto.getRandomValues(new Uint8Array(24));
    apiKey = btoa(String.fromCharCode(...bytes))
      .replaceAll('+', '-')
      .replaceAll('/', '_');
  }

  async function copyKey() {
    copyBlocked = false;
    try {
      await navigator.clipboard.writeText(apiKey);
      copied = true;
      setTimeout(() => (copied = false), 2_000);
    } catch {
      copyBlocked = true;
    }
  }

  async function saveKey() {
    const current = site!;
    keyBusy = true;
    keyFailure = null;
    try {
      const applied = unwrap(
        await api.PUT('/api/v1/websites/{id}', {
          params: { path: { id } },
          // Everything else as stored; leaving `units` out keeps them.
          body: {
            name: current.name,
            hostname: current.hostname,
            page_title: current.page_title,
            about_station_html: current.about_station_html,
            primary_station_key: current.primary_station_key,
            snow_enabled: current.snow_enabled,
            snow_station_key: current.snow_station_key,
            air_quality_enabled: current.air_quality_enabled,
            air_quality_station_key: current.air_quality_station_key,
            apple_app_id: current.apple_app_id,
            is_portal: current.is_portal,
            is_default_tls: current.is_default_tls,
            tls_cert_path: current.tls_cert_path ?? null,
            tls_key_path: current.tls_key_path ?? null,
            json_api_key: apiKey.trim()
          }
        })
      );
      saves.accept(applied);
      await config.refresh();
      toast('Saved.', 'success');
    } catch (e) {
      keyFailure = asFailure(e);
    } finally {
      keyBusy = false;
    }
  }

  async function register() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(
        await api.POST('/api/v1/websites/{id}/radar', {
          params: { path: { id } },
          body: { token }
        })
      );
      saves.accept(applied);
      await config.refresh();
      token = '';
      toast(copy.extras.registered, 'success');
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }

  async function turnOff() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(
        await api.DELETE('/api/v1/websites/{id}/radar', { params: { path: { id } } })
      );
      saves.accept(applied);
      await config.refresh();
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }
</script>

<Section title={copy.extras.radarHeading}>
  <form
    class="form"
    novalidate
    onsubmit={(e) => {
      e.preventDefault();
      if (!busy && token) void register();
    }}
  >
    <p class="muted">{copy.extras.radarBlurb}</p>

    {#if site?.radar_enabled}
      <Status
        tone="success"
        label={common.on}
        sentence={site.radar_registered_at
          ? copy.extras.registeredOn(stamp(site.radar_registered_at))
          : null}
      />
    {:else}
      <Status tone="neutral" label={common.off} sentence={copy.extras.notRegistered} />
    {/if}

    <Field copy={copy.fields.radarToken} error={failure?.fields.get('token')}>
      {#snippet children({ id: fid, describedBy, invalid })}
        <input
          id={fid}
          class="w-md"
          type="text"
          bind:value={token}
          autocomplete="off"
          spellcheck="false"
          aria-describedby={describedBy}
          aria-invalid={invalid}
        />
      {/snippet}
    </Field>

    {#if failure}
      <Notice tone="danger" title={copy.extras.registerFailed} role="alert">
        <p>{failure.summary}</p>
      </Notice>
    {/if}

    <div class="actions">
      <button class="btn btn-primary" type="submit" disabled={busy || !token}>
        {site?.radar_enabled ? copy.extras.reregister : copy.extras.register}
      </button>
      {#if site?.radar_enabled}
        <button class="btn" type="button" onclick={turnOff} disabled={busy}>
          {copy.extras.turnOff}
        </button>
      {/if}
    </div>
  </form>
</Section>

<Section title={copy.extras.jsonHeading}>
  <form
    class="form"
    novalidate
    onsubmit={(e) => {
      e.preventDefault();
      if (!keyBusy && site) void saveKey();
    }}
  >
    {#if site?.json_api_key}
      <Status tone="success" label={common.on} sentence={copy.extras.jsonOn} />
    {:else}
      <Status tone="neutral" label={common.off} sentence={copy.extras.jsonOff} />
    {/if}

    <Field copy={copy.fields.jsonApiKey} error={keyFailure?.fields.get('json_api_key')}>
      {#snippet children({ id: fid, describedBy, invalid })}
        <input
          id={fid}
          class="w-md"
          type="text"
          bind:value={apiKey}
          maxlength="128"
          autocomplete="off"
          spellcheck="false"
          aria-describedby={describedBy}
          aria-invalid={invalid}
        />
      {/snippet}
    </Field>

    {#if copyBlocked}
      <p class="muted">{copy.extras.copyBlocked}</p>
    {/if}

    {#if keyFailure && keyFailure.fields.size === 0}
      <Notice tone="danger" title={copy.extras.jsonSaveFailed} role="alert">
        <p>{keyFailure.summary}</p>
      </Notice>
    {/if}

    <div class="actions">
      <button class="btn btn-primary" type="submit" disabled={keyBusy || !site}>
        {keyBusy ? common.saving : common.save}
      </button>
      <button class="btn" type="button" onclick={generateKey} disabled={keyBusy}>
        {copy.extras.generate}
      </button>
      <button class="btn" type="button" onclick={copyKey} disabled={!apiKey}>
        {copied ? common.copied : common.copy}
      </button>
    </div>
  </form>
</Section>
