<!--
  Website extras: the radar map's registration. Its failure is a remote call's failure, so it
  is shown inline rather than as a save error.
-->
<script lang="ts">
  import { page } from '$app/state';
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
