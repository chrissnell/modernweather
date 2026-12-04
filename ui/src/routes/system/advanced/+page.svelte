<!--
  Advanced: listener addresses and ports, the raw settings, metrics.
  The CORS allowlist is read at startup only. A change to the admin address or port moves
  this page, so saving it needs an explicit confirmation with the new address shown;
  a browser does not follow.
-->
<script lang="ts">
  import { untrack } from 'svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, system as copy } from '$lib/copy';
  import { Field, Notice, PageHeader, Section, toast } from '$lib/ui';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';

  const listener = $derived(config.listener);

  let mgmtAddr = $state('');
  let mgmtPort = $state('');
  let mgmtCert = $state('');
  let mgmtKey = $state('');
  let httpPort = $state('');
  let httpsPort = $state('');
  let listenAddr = $state('');
  let grpcPort = $state('');
  let loadedFor = $state<string | null>(null);

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);

  $effect(() => {
    void config.load();
  });

  $effect(() => {
    const view = listener;
    const stamp = `${config.generation}`;
    if (!view || untrack(() => loadedFor) === stamp) return;
    mgmtAddr = view.management_listen_addr;
    mgmtPort = String(view.management_port);
    mgmtCert = view.management_tls_cert_path ?? '';
    mgmtKey = view.management_tls_key_path ?? '';
    httpPort = String(view.http_port);
    httpsPort = view.https_port ? String(view.https_port) : '';
    listenAddr = view.listen_addr;
    grpcPort = String(view.grpc_port);
    loadedFor = stamp;
  });

  /** Whether saving moves the screen the operator is looking at. */
  const moves = $derived(
    Boolean(
      listener &&
        (mgmtAddr !== listener.management_listen_addr ||
          mgmtPort !== String(listener.management_port))
    )
  );
  const newUrl = $derived(`${mgmtCert ? 'https' : 'http'}://${mgmtAddr}:${mgmtPort}/`);

  function build(): Schemas['ListenerInput'] {
    return {
      listen_addr: listenAddr,
      http_port: Number(httpPort),
      https_port: httpsPort ? Number(httpsPort) : null,
      grpc_port: Number(grpcPort),
      management_listen_addr: mgmtAddr,
      management_port: Number(mgmtPort),
      management_tls_cert_path: mgmtCert || null,
      management_tls_key_path: mgmtKey || null
    };
  }

  async function propose() {
    failure = null;
    preview = null;
    try {
      preview = previewSentence(
        await previewChange({ change: 'put_listener', listener: build() })
      );
    } catch (e) {
      failure = asFailure(e);
    }
  }

  async function save() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(await api.PUT('/api/v1/website-server', { body: build() }));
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

  function downloadConfig() {
    const text = JSON.stringify(config.value, null, 2);
    const url = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
    const a = document.createElement('a');
    a.href = url;
    a.download = 'configuration.json';
    a.click();
    URL.revokeObjectURL(url);
  }

  const err = (p: string) => failure?.fields.get(p);
</script>

<svelte:head><title>{copy.advanced.title} · ModernWeather</title></svelte:head>

<PageHeader title={copy.advanced.title} />

<Section title={copy.advanced.sections.admin} id="addresses">
  <div class="form">
    <div class="form-row">
      <Field copy={copy.fields.managementListenAddr} required error={err('management_listen_addr')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            class="w-md"
            value={mgmtAddr}
            oninput={(e) => (mgmtAddr = e.currentTarget.value)}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
      <Field copy={copy.fields.managementPort} required error={err('management_port')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            class="w-xs" type="number"
            value={mgmtPort}
            oninput={(e) => (mgmtPort = e.currentTarget.value)}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
    </div>
    <Field copy={copy.fields.managementTlsCert} error={err('management_tls_cert_path')}>
      {#snippet children({ id, describedBy })}
        <input
          {id}
          class="path"
          value={mgmtCert}
          oninput={(e) => (mgmtCert = e.currentTarget.value)}
          aria-describedby={describedBy}
          spellcheck={false}
        />
      {/snippet}
    </Field>
    <Field copy={copy.fields.managementTlsKey} error={err('management_tls_key_path')}>
      {#snippet children({ id, describedBy })}
        <input
          {id}
          class="path"
          value={mgmtKey}
          oninput={(e) => (mgmtKey = e.currentTarget.value)}
          aria-describedby={describedBy}
          spellcheck={false}
        />
      {/snippet}
    </Field>

    {#if listener && listener.management_bound_addr !== listener.management_listen_addr}
      <Notice tone="warning">
        <p>
          {copy.advanced.boundElsewhere(
            listener.management_bound_addr,
            listener.management_listen_addr
          )}
        </p>
      </Notice>
    {/if}

    <div class="form-row">
      <Field copy={copy.fields.listenAddr} required error={err('listen_addr')}>
        {#snippet children({ id, describedBy })}
          <input
            {id}
            class="w-md"
            value={listenAddr}
            oninput={(e) => (listenAddr = e.currentTarget.value)}
            aria-describedby={describedBy}
          />
        {/snippet}
      </Field>
      <Field copy={copy.fields.httpPort} required error={err('http_port')}>
        {#snippet children({ id, describedBy })}
          <input
            {id}
            class="w-xs" type="number"
            value={httpPort}
            oninput={(e) => (httpPort = e.currentTarget.value)}
            aria-describedby={describedBy}
          />
        {/snippet}
      </Field>
      <Field copy={copy.fields.httpsPort} error={err('https_port')}>
        {#snippet children({ id, describedBy })}
          <input
            {id}
            class="w-xs" type="number"
            value={httpsPort}
            oninput={(e) => (httpsPort = e.currentTarget.value)}
            aria-describedby={describedBy}
          />
        {/snippet}
      </Field>
    </div>
    <Field copy={copy.fields.grpcPort} required error={err('grpc_port')}>
      {#snippet children({ id, describedBy })}
        <input
          {id}
          class="w-xs" type="number"
          value={grpcPort}
          oninput={(e) => (grpcPort = e.currentTarget.value)}
          aria-describedby={describedBy}
        />
      {/snippet}
    </Field>

    {#if moves}
      <Notice tone="warning">
        <p>{copy.advanced.portChangeWarning(newUrl)}</p>
      </Notice>
    {/if}
    {#if failure}
      <Notice tone="danger" role="alert" title={failure.summary} />
    {/if}

    {#if preview}
      <p class="preview">{preview}</p>
      <div class="actions">
        <button
          class="btn {moves ? 'btn-danger' : 'btn-primary'}"
          type="button"
          onclick={save}
          disabled={busy}
        >
          {moves ? copy.advanced.portChangeConfirm : common.save}
        </button>
        <button class="btn" type="button" onclick={() => (preview = null)}>{common.cancel}</button>
      </div>
    {:else}
      <div class="actions">
        <button class="btn btn-primary" type="button" onclick={propose} disabled={busy}>
          {common.save}
        </button>
      </div>
    {/if}
  </div>
</Section>

<Section title={copy.advanced.sections.raw} id="raw">
  <div class="line">
    <p class="muted">{copy.advanced.rawNote}</p>
    <button class="btn btn-sm" type="button" onclick={downloadConfig} disabled={!config.value}>
      {common.download}
    </button>
  </div>
</Section>

<Section title={copy.advanced.sections.metrics} id="metrics">
  <div class="line">
    <p class="muted">{copy.advanced.metricsNote}</p>
    <a class="btn btn-sm" href="/metrics" target="_blank" rel="noreferrer">
      {copy.advanced.openMetrics}
    </a>
  </div>
</Section>

<style>
  .path {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .preview {
    font-weight: 600;
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    flex-wrap: wrap;
    max-width: var(--form-max);
  }
</style>
