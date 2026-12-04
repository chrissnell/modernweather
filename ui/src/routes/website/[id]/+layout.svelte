<script lang="ts">
  import { page } from '$app/state';
  import { config } from '$lib/live/config.svelte';
  import { website as copy } from '$lib/copy';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { PageHeader, SubNav } from '$lib/ui';
  import type { Snippet } from 'svelte';

  let { children }: { children: Snippet } = $props();

  const id = $derived(Number(page.params.id));
  const site = $derived(config.website(id));
  const component = $derived(
    stream.components.find((c) => c.display.section === 'website' && c.id.endsWith(`:${id}`))
  );

  $effect(() => {
    if (!config.value) void config.load();
  });

  const base = $derived(`/website/${id}`);
  const items = $derived([
    { href: base, label: copy.settings.title },
    { href: `${base}/features`, label: copy.extras.title },
    { href: `${base}/certificate`, label: copy.certificate.title }
  ]);
</script>

<svelte:head><title>{site?.name ?? copy.index.title} · RemoteWeather</title></svelte:head>

<PageHeader
  title={site?.name ?? `Website ${id}`}
  description={site?.hostname || null}
  back={{ href: '/website', label: copy.index.title }}
>
  {#snippet status()}
    {#if component}
      <StatusBadge badge={component.badge} state={component.state} />
    {/if}
  {/snippet}
</PageHeader>

<SubNav {items} />

{@render children()}
