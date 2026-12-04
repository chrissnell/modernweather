<!--
  Station settings. Save previews first (what it will restart), then commits; the shell's
  banner reports whether it took.
-->
<script lang="ts">
  import { tick } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, destinations, stations as copy } from '$lib/copy';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import StationForm from '$lib/fragments/StationForm.svelte';
  import { Dialog, Notice, Section, toast } from '$lib/ui';

  const key = $derived(page.params.key ?? '');
  const station = $derived(config.station(key));

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let pending = $state<Schemas['StationInput'] | null>(null);
  let preview = $state<string | null>(null);
  let previewing = $state(false);
  let previewEl = $state<HTMLElement | null>(null);
  let confirmDelete = $state(false);
  let deletionConsequence = $state<string | null>(null);

  // A deletion's consequences come from the same `plan()` dry run as the save preview.
  $effect(() => {
    if (!confirmDelete) return;
    void (async () => {
      try {
        deletionConsequence = previewSentence(
          await previewChange({ change: 'delete_station', key })
        );
      } catch (e) {
        deletionConsequence = asFailure(e).summary;
      }
    })();
  });

  /** Runs `plan()` on the proposed configuration and names what the save will restart. */
  async function propose(input: Schemas['StationInput']) {
    pending = input;
    previewing = true;
    failure = null;
    preview = null;
    try {
      preview = previewSentence(
        await previewChange({ change: 'put_station', key, station: input })
      );
      await tick();
      previewEl?.scrollIntoView({ block: 'nearest' });
    } catch (e) {
      const f = asFailure(e);
      // A 422 belongs on the fields; it is not a reason to hide Save mid-edit.
      failure = f;
      if (f.status !== 422) preview = null;
    } finally {
      previewing = false;
    }
  }

  async function save() {
    if (!pending) return;
    busy = true;
    failure = null;
    try {
      const applied = unwrap(
        await api.PUT('/api/v1/stations/{key}', { params: { path: { key } }, body: pending })
      );
      saves.accept(applied);
      await config.refresh();
      pending = null;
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
        await api.DELETE('/api/v1/stations/{key}', { params: { path: { key } } })
      );
      saves.accept(applied);
      await config.refresh();
      await goto('/stations');
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    }
  }

  const sharedWith = $derived.by(() => {
    const keys = station?.shared_with ?? [];
    return destinations.filter((d) => keys.includes(d.service));
  });
</script>

{#if station}
  <!--
    Keyed on the station: SvelteKit reuses this component across stations and the form seeds
    once, so without the key it would show (and save) the previous station's values.
  -->
  {#key station.key}
    <StationForm
      {station}
      busy={busy || previewing}
      {failure}
      onsubmit={propose}
      confirm={preview && pending ? confirmSave : undefined}
    />
  {/key}

  {#snippet confirmSave()}
    <div class="preview" bind:this={previewEl}>
      <Notice tone="neutral" title={preview} role="status">
        {#snippet actions()}
          <button type="button" class="btn btn-primary" onclick={save} disabled={busy}>
            {busy ? common.saving : common.save}
          </button>
          <button
            type="button"
            class="btn"
            onclick={() => {
              pending = null;
              preview = null;
            }}
          >
            {common.cancel}
          </button>
        {/snippet}
      </Notice>
    </div>
  {/snippet}

  <div class="after">
    <Section title={copy.settings.sections.sharing}>
      {#if sharedWith.length === 0}
        <p class="muted">{copy.settings.sharedWithNone}</p>
      {:else}
        <ul class="shared">
          {#each sharedWith as d (d.service)}
            <li><a href={d.href}>{d.label}</a></li>
          {/each}
        </ul>
      {/if}
    </Section>

    <Section title={copy.settings.sections.remove}>
      <div class="remove">
        <button type="button" class="btn" onclick={() => (confirmDelete = true)}>
          {copy.settings.removeButton}
        </button>
        <span class="dim">{copy.settings.removeHint}</span>
      </div>
    </Section>
  </div>

  <Dialog role="alertdialog" bind:open={confirmDelete} title={copy.settings.deleteTitle}>
    <p>{copy.settings.deleteBody}</p>
    {#if deletionConsequence}
      <p class="consequence">{deletionConsequence}</p>
    {/if}
    {#snippet actions()}
      <button type="button" class="btn" onclick={() => (confirmDelete = false)}>
        {common.cancel}
      </button>
      <button type="button" class="btn btn-danger" onclick={remove}>
        {copy.settings.deleteConfirm}
      </button>
    {/snippet}
  </Dialog>
{:else if config.loading}
  <p class="muted">{common.loading}</p>
{:else}
  <p class="muted">{copy.settings.notFound}</p>
{/if}

<style>
  .preview {
    max-width: var(--form-max);
    margin-top: var(--space-5);
    scroll-margin-bottom: var(--space-5);
  }
  .after {
    max-width: var(--form-max);
    margin-top: var(--space-8);
  }
  .shared {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .remove {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    flex-wrap: wrap;
  }
  .consequence {
    margin-top: var(--space-2);
    color: var(--ink-2);
  }
</style>
