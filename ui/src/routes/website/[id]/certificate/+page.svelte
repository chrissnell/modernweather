<!--
  Website security certificate. Every certificate problem is a warning on save, never a
  block: the file may be about to exist, or be replacing an expired one.
-->
<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { page } from '$app/state';
  import { untrack } from 'svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import { common, website as copy } from '$lib/copy';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import { Field, Notice, Status, toast } from '$lib/ui';

  const id = $derived(Number(page.params.id));
  const site = $derived(config.website(id));

  let certPath = $state('');
  let keyPath = $state('');
  let loadedFor = $state<string | null>(null);
  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);

  $effect(() => {
    if (!config.value) void config.load();
  });

  $effect(() => {
    const current = site;
    const key = `${id}:${config.generation}`;
    if (!current || untrack(() => loadedFor) === key) return;
    certPath = current.tls_cert_path ?? '';
    keyPath = current.tls_key_path ?? '';
    loadedFor = key;
  });

  function build() {
    const current = site!;
    return {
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
      tls_cert_path: certPath || null,
      tls_key_path: keyPath || null
    };
  }

  async function propose() {
    failure = null;
    preview = null;
    try {
      preview = previewSentence(
        await previewChange({ change: 'put_website', id, website: build() })
      );
    } catch (e) {
      failure = asFailure(e);
    }
  }

  async function save() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(
        await api.PUT('/api/v1/websites/{id}', { params: { path: { id } }, body: build() })
      );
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
</script>

{#if site}
  <form
    class="form"
    novalidate
    onsubmit={(e) => {
      e.preventDefault();
      if (!busy) void propose();
    }}
  >
    {#if !site.tls_cert_path}
      <Status tone="neutral" label={copy.index.certNotSet} sentence={copy.certificate.noCertificate} />
    {/if}

    <Field copy={copy.fields.tlsCertPath} error={failure?.fields.get('tls_cert_path')}>
      {#snippet children({ id: fid, describedBy, invalid })}
        <input
          id={fid}
          class="path"
          type="text"
          bind:value={certPath}
          placeholder="/etc/letsencrypt/live/weather.example.com/fullchain.pem"
          autocomplete="off"
          spellcheck="false"
          aria-describedby={describedBy}
          aria-invalid={invalid}
        />
      {/snippet}
    </Field>

    <Field copy={copy.fields.tlsKeyPath} error={failure?.fields.get('tls_key_path')}>
      {#snippet children({ id: fid, describedBy, invalid })}
        <input
          id={fid}
          class="path"
          type="text"
          bind:value={keyPath}
          placeholder="/etc/letsencrypt/live/weather.example.com/privkey.pem"
          autocomplete="off"
          spellcheck="false"
          aria-describedby={describedBy}
          aria-invalid={invalid}
        />
      {/snippet}
    </Field>

    <ul class="notes">
      <li>{copy.certificate.saveWarningNote}</li>
      <li>{copy.certificate.sniNote}</li>
      <li>{copy.certificate.unavailable}</li>
    </ul>

    {#if failure}
      <FailureNotice {failure} shown={["tls_cert_path", "tls_key_path"]} />
    {/if}

    {#if preview}
      <Notice tone="neutral" title={preview}>
        {#snippet actions()}
          <button class="btn btn-primary" type="button" onclick={save} disabled={busy}>
            {busy ? common.saving : common.save}
          </button>
          <button class="btn" type="button" onclick={() => (preview = null)}>{common.cancel}</button>
        {/snippet}
      </Notice>
    {:else}
      <div class="actions">
        <button class="btn btn-primary" type="submit" disabled={busy}>{common.save}</button>
      </div>
    {/if}
  </form>
{:else}
  <p class="dim">{copy.settings.notFound}</p>
{/if}

<style>
  .path {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .notes {
    margin: 0;
    padding-left: 1.1em;
    font-size: var(--text-sm);
    color: var(--ink-2);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
</style>
