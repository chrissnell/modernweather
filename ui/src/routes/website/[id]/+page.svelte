<!--
  Website settings. A hostname another site already uses is rejected by the preview
  (RouteConflict), and that error lands on the hostname field.
-->
<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { untrack } from 'svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, website as copy } from '$lib/copy';
  import { UNIT_CHOICES, UNIT_PRESETS } from '$lib/copy/website';
  import {
    UNIT_QUANTITIES,
    hasOverride,
    unitsFromView,
    unitsToInput,
    type UnitsForm
  } from '$lib/website-units';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import { Dialog, Field, Notice, Section, Switch, toast } from '$lib/ui';

  const id = $derived(Number(page.params.id));
  const site = $derived(config.website(id));

  let name = $state('');
  let hostname = $state('');
  let pageTitle = $state('');
  let aboutHtml = $state('');
  let primaryStation = $state('');
  let snowEnabled = $state(false);
  let snowStation = $state('');
  let airEnabled = $state(false);
  let airStation = $state('');
  let appleAppId = $state('');
  let isPortal = $state(false);
  let isDefaultTls = $state(false);
  let units = $state<UnitsForm>(unitsFromView(undefined));
  let showOverrides = $state(false);
  let loadedFor = $state<string | null>(null);

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);
  let confirmDelete = $state(false);
  let deletionConsequence = $state<string | null>(null);

  $effect(() => {
    if (!config.value) void config.load();
  });

  // Seeded when the configuration arrives and again after a save, not in between:
  // re-reading mid-edit would throw away what was typed.
  $effect(() => {
    const current = site;
    const stamp = `${id}:${config.generation}`;
    if (!current || untrack(() => loadedFor) === stamp) return;
    name = current.name;
    hostname = current.hostname;
    pageTitle = current.page_title;
    aboutHtml = current.about_station_html;
    primaryStation = current.primary_station_key ?? '';
    snowEnabled = current.snow_enabled;
    snowStation = current.snow_station_key ?? '';
    airEnabled = current.air_quality_enabled;
    airStation = current.air_quality_station_key ?? '';
    appleAppId = current.apple_app_id;
    isPortal = current.is_portal;
    isDefaultTls = current.is_default_tls;
    units = unitsFromView(current.units);
    showOverrides = hasOverride(units);
    loadedFor = stamp;
  });

  $effect(() => {
    if (!confirmDelete) return;
    void (async () => {
      try {
        deletionConsequence = previewSentence(
          await previewChange({ change: 'delete_website', id })
        );
      } catch (e) {
        deletionConsequence = asFailure(e).summary;
      }
    })();
  });

  function build(): Schemas['WebsiteInput'] {
    return {
      name,
      hostname,
      page_title: pageTitle,
      about_station_html: aboutHtml,
      primary_station_key: primaryStation || null,
      snow_enabled: snowEnabled,
      snow_station_key: snowEnabled ? snowStation || null : null,
      air_quality_enabled: airEnabled,
      air_quality_station_key: airEnabled ? airStation || null : null,
      apple_app_id: appleAppId,
      is_portal: isPortal,
      is_default_tls: isDefaultTls,
      tls_cert_path: site?.tls_cert_path ?? null,
      tls_key_path: site?.tls_key_path ?? null,
      units: unitsToInput(units)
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

  async function remove() {
    confirmDelete = false;
    try {
      const applied = unwrap(
        await api.DELETE('/api/v1/websites/{id}', { params: { path: { id } } })
      );
      saves.accept(applied);
      await config.refresh();
      await goto('/website');
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    }
  }

  const err = (p: string) => failure?.fields.get(p);
</script>

{#snippet stationSelect(fid: string, describedBy: string, value: string, set: (v: string) => void)}
  <select
    id={fid}
    class="w-md"
    onchange={(e) => set(e.currentTarget.value)}
    aria-describedby={describedBy}
  >
    <option value="" selected={value === ''}>{common.none}</option>
    {#each config.stations as s (s.key)}
      <option value={s.key} selected={s.key === value}>{s.name}</option>
    {/each}
  </select>
{/snippet}

{#if site}
  <form
    class="settings"
    novalidate
    onsubmit={(e) => {
      e.preventDefault();
      if (!busy) void propose();
    }}
  >
    <Section title={copy.settings.sections.identity}>
      <div class="form">
        <Field copy={copy.fields.name} required error={err('name')}>
          {#snippet children({ id: fid, describedBy, invalid })}
            <input
              id={fid}
              class="w-md"
              type="text"
              bind:value={name}
              aria-describedby={describedBy}
              aria-invalid={invalid}
            />
          {/snippet}
        </Field>
        <Field copy={copy.fields.hostname} error={err('hostname')}>
          {#snippet children({ id: fid, describedBy, invalid })}
            <input
              id={fid}
              class="w-md"
              type="text"
              bind:value={hostname}
              placeholder="weather.example.com"
              autocomplete="off"
              spellcheck="false"
              aria-describedby={describedBy}
              aria-invalid={invalid}
            />
          {/snippet}
        </Field>
        <Field copy={copy.fields.isDefaultTls}>
          {#snippet children({ id: fid, describedBy })}
            <Switch
              id={fid}
              {describedBy}
              checked={isDefaultTls}
              onchange={(n) => (isDefaultTls = n)}
            />
          {/snippet}
        </Field>
      </div>
    </Section>

    <Section title={copy.settings.sections.content}>
      <div class="form">
        <Field copy={copy.fields.pageTitle} error={err('page_title')}>
          {#snippet children({ id: fid, describedBy, invalid })}
            <input
              id={fid}
              type="text"
              bind:value={pageTitle}
              aria-describedby={describedBy}
              aria-invalid={invalid}
            />
          {/snippet}
        </Field>
        <Field copy={copy.fields.aboutHtml} error={err('about_station_html')}>
          {#snippet children({ id: fid, describedBy, invalid })}
            <textarea
              id={fid}
              class="code"
              rows="6"
              bind:value={aboutHtml}
              aria-describedby={describedBy}
              aria-invalid={invalid}
            ></textarea>
          {/snippet}
        </Field>
        <Field copy={copy.fields.primaryStation} error={err('primary_station_key')}>
          {#snippet children({ id: fid, describedBy })}
            {@render stationSelect(fid, describedBy, primaryStation, (v) => (primaryStation = v))}
          {/snippet}
        </Field>
      </div>
    </Section>

    <Section title={copy.settings.sections.features}>
      <div class="form">
        <Field copy={copy.fields.snowEnabled}>
          {#snippet children({ id: fid, describedBy })}
            <Switch id={fid} {describedBy} checked={snowEnabled} onchange={(n) => (snowEnabled = n)} />
          {/snippet}
        </Field>
        {#if snowEnabled}
          <Field copy={copy.fields.snowStation} error={err('snow_station_key')}>
            {#snippet children({ id: fid, describedBy })}
              {@render stationSelect(fid, describedBy, snowStation, (v) => (snowStation = v))}
            {/snippet}
          </Field>
        {/if}
        <Field copy={copy.fields.airQualityEnabled}>
          {#snippet children({ id: fid, describedBy })}
            <Switch id={fid} {describedBy} checked={airEnabled} onchange={(n) => (airEnabled = n)} />
          {/snippet}
        </Field>
        {#if airEnabled}
          <Field copy={copy.fields.airQualityStation} error={err('air_quality_station_key')}>
            {#snippet children({ id: fid, describedBy })}
              {@render stationSelect(fid, describedBy, airStation, (v) => (airStation = v))}
            {/snippet}
          </Field>
        {/if}
        <Field copy={copy.fields.isPortal}>
          {#snippet children({ id: fid, describedBy })}
            <Switch id={fid} {describedBy} checked={isPortal} onchange={(n) => (isPortal = n)} />
          {/snippet}
        </Field>
      </div>
    </Section>

    <Section title={copy.settings.sections.units}>
      <div class="form">
        <p class="muted">{copy.units.blurb}</p>
        <Field copy={copy.units.preset} error={err('units.preset')}>
          {#snippet children({ id: fid, describedBy, invalid })}
            <select
              id={fid}
              class="w-md"
              bind:value={units.preset}
              aria-describedby={describedBy}
              aria-invalid={invalid}
            >
              {#each UNIT_PRESETS as p (p)}
                <option value={p}>{copy.units.presets[p]}</option>
              {/each}
            </select>
          {/snippet}
        </Field>
        <details class="change-one" bind:open={showOverrides}>
          <summary>{copy.units.changeOne}</summary>
          <p class="hint">{copy.units.changeOneHint}</p>
          <div class="form">
            {#each UNIT_QUANTITIES as q (q)}
              <Field copy={copy.units.quantities[q]} error={err(`units.${q}`)}>
                {#snippet children({ id: fid, describedBy, invalid })}
                  <select
                    id={fid}
                    class="w-md"
                    bind:value={units.overrides[q]}
                    aria-describedby={describedBy}
                    aria-invalid={invalid}
                  >
                    <option value="">{copy.units.samePreset}</option>
                    {#each UNIT_CHOICES[q] as code (code)}
                      <option value={code}>{copy.units.unitNames[code]}</option>
                    {/each}
                  </select>
                {/snippet}
              </Field>
            {/each}
          </div>
        </details>
      </div>
    </Section>

    <Section title={copy.settings.sections.app}>
      <div class="form">
        <Field copy={copy.fields.appleAppId} error={err('apple_app_id')}>
          {#snippet children({ id: fid, describedBy, invalid })}
            <input
              id={fid}
              class="w-md"
              type="text"
              bind:value={appleAppId}
              autocomplete="off"
              spellcheck="false"
              aria-describedby={describedBy}
              aria-invalid={invalid}
            />
          {/snippet}
        </Field>
      </div>
    </Section>

    <div class="form end">
      {#if failure}
        <FailureNotice {failure} shown={["about_station_html", "air_quality_station_key", "apple_app_id", "hostname", "name", "page_title", "primary_station_key", "snow_station_key", "units.preset", "units.temperature", "units.speed", "units.pressure", "units.rain", "units.snow", "units.distance"]} />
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
    </div>
  </form>

  <div class="danger">
  <Section title={copy.settings.sections.danger}>
    <div class="remove">
      <p class="muted">{copy.settings.deleteBody}</p>
      <button class="btn" type="button" onclick={() => (confirmDelete = true)}>
        {copy.settings.deleteButton}
      </button>
    </div>
  </Section>
  </div>

  <Dialog role="alertdialog" bind:open={confirmDelete} title={copy.settings.deleteTitle}>
    <p>{copy.settings.deleteBody}</p>
    {#if deletionConsequence}
      <p class="muted consequence">{deletionConsequence}</p>
    {/if}
    {#snippet actions()}
      <button class="btn" type="button" onclick={() => (confirmDelete = false)}>{common.cancel}</button>
      <button class="btn btn-danger" type="button" onclick={remove}>{copy.settings.deleteConfirm}</button>
    {/snippet}
  </Dialog>
{:else if config.loading}
  <p class="dim">{common.loading}</p>
{:else}
  <p class="dim">{copy.settings.notFound}</p>
{/if}

<style>
  .danger {
    margin-top: var(--space-7);
  }
  .code {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .end {
    margin-top: var(--space-6);
  }
  .remove {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    flex-wrap: wrap;
    max-width: var(--form-max);
  }
  .consequence {
    margin-top: var(--space-2);
  }
  .change-one summary {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--link);
    cursor: pointer;
  }
  .change-one .hint {
    margin-top: var(--space-2);
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .change-one .form {
    margin-top: var(--space-4);
  }
</style>
