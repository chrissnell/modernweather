<!-- Add a station: the type chooser, then that type's form (`StationForm`, shared with edit). -->
<script lang="ts">
  import { goto } from '$app/navigation';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { stations as copy } from '$lib/copy';
  import { config } from '$lib/live/config.svelte';
  import { saves } from '$lib/live/save.svelte';
  import StationForm from '$lib/fragments/StationForm.svelte';
  import { PageHeader, toast } from '$lib/ui';

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);

  async function create(input: Schemas['StationInput']) {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(await api.POST('/api/v1/stations', { body: input }));
      saves.accept(applied);
      await config.refresh();
      toast('Station added.', 'success');
      await goto(`/stations/${input.key ?? ''}/status`);
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:head><title>{copy.add.title} · RemoteWeather</title></svelte:head>

<PageHeader title={copy.add.title} back={{ href: '/stations', label: copy.list.title }} />

<StationForm {busy} {failure} onsubmit={create} />
