<!--
  The weather database. A connection failure is not a validation failure: saving a
  connection the database refuses is a legitimate save (it may be down, or not set up yet),
  so the save succeeds and the status at the top reports what happened.
-->
<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { untrack } from 'svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import { common, storage as copy } from '$lib/copy';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import ScheduleLine from '$lib/components/ScheduleLine.svelte';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { Field, Notice, PageHeader, Section, toast } from '$lib/ui';

  const current = $derived(config.storage);
  // Daily totals in the database roll over at each station's midnight, so a save is
  // refused while any station has no time zone. Say so before the operator hits it.
  const zoneless = $derived(config.stations.filter((s) => !s.timezone));

  let host = $state('');
  let port = $state('5432');
  let database = $state('');
  let user = $state('');
  let password = $state('');
  let sslMode = $state('require');
  let loadedFor = $state<string | null>(null);

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);

  $effect(() => {
    void config.load();
  });

  $effect(() => {
    const view = current;
    const stamp = `${config.generation}`;
    if (!view || untrack(() => loadedFor) === stamp) return;
    host = view.host;
    database = view.database;
    // The connection string is never returned (D-67), so user and password are write-only.
    user = '';
    password = '';
    loadedFor = stamp;
  });

  const components = $derived(
    stream.components.filter(
      (c) => c.id.startsWith('db:') || c.id.startsWith('writer:') || c.id.startsWith('window:')
    )
  );
  const unreachable = $derived(
    components.some((c) => c.state === 'failed' || c.state === 'backoff')
  );

  /**
   * The store takes one connection string; it is assembled from fields so nobody has to
   * write libpq URL syntax. A save replaces the whole string and the stored one is never
   * sent here, so a blank password cannot mean "keep it" -- `blocked` refuses instead.
   */
  function url(): string {
    const auth = user ? `${encodeURIComponent(user)}${password ? `:${encodeURIComponent(password)}` : ''}@` : '';
    const query = sslMode ? `?sslmode=${encodeURIComponent(sslMode)}` : '';
    return `postgres://${auth}${host}${port ? `:${port}` : ''}/${database}${query}`;
  }

  async function propose() {
    failure = null;
    preview = null;
    try {
      preview = previewSentence(
        await previewChange({ change: 'put_storage', storage: { url: url() } })
      );
    } catch (e) {
      failure = asFailure(e);
    }
  }

  async function save() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(await api.POST('/api/v1/storage', { body: { url: url() } }));
      saves.accept(applied);
      await config.refresh();
      preview = null;
      password = '';
      toast('Saved.', 'success');
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }

  const err = (p: string) => failure?.fields.get(p);

  /** Why Save is refused, or `null`. */
  const blocked = $derived.by(() => {
    if (!host || !database) return copy.database.missingHostOrName;
    if (!user || !password) return copy.database.credentialsNeeded;
    return null;
  });
</script>

<svelte:head><title>{copy.database.title} · ModernWeather</title></svelte:head>

<PageHeader
  title={copy.database.title}
  description={copy.database.blurb}
  back={{ href: '/data-storage', label: copy.index.title }}
/>

<div class="status" aria-live="polite">
  {#if !current}
    <Notice tone="warning" title={copy.database.noDatabase.heading}>
      <p>{copy.database.noDatabase.body}</p>
    </Notice>
  {:else if unreachable}
    <Notice tone="danger" title={copy.database.unreachable.heading} role="alert">
      <p>{copy.database.unreachable.body}</p>
    </Notice>
  {/if}

  {#if zoneless.length > 0}
    <Notice tone="warning" title={copy.database.needsZone.heading}>
      <p>
        {copy.database.needsZone.body}
        {#each zoneless as s, i (s.key)}{i > 0 ? ', ' : ''}<a href={`/stations/${s.key}`}>{s.name}</a>{/each}
      </p>
    </Notice>
  {/if}

  {#if current}
    {#if components.length === 0}
      <p class="muted">{copy.database.nothingWriting}</p>
    {:else}
      <ul class="parts">
        {#each components as c (c.id)}
          <li>
            <span class="name">{c.display.name}</span>
            <div class="detail">
              <StatusBadge badge={c.badge} state={c.state} sentence={c.sentence} />
              <ScheduleLine schedule={c.schedule} now={stream.now} />
              {#each c.notes as note (note)}
                <p class="dim">{note}</p>
              {/each}
              {#if c.last_error}
                <details>
                  <summary>{common.details}</summary>
                  <pre>{c.last_error}</pre>
                </details>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
      <p class="dim">{copy.database.summaryHistoryNote}</p>
    {/if}
  {/if}
</div>

<Section title={copy.database.sections.connection}>
  {#if !current}
    <details class="setup">
      <summary>{copy.database.setup.summary}</summary>
      <p>{copy.database.setup.body}</p>
      <pre><code>{copy.database.setup.sql}</code></pre>
      <p>{copy.database.setup.after}</p>
    </details>
  {/if}

  <form
    class="form"
    novalidate
    onsubmit={(e) => {
      e.preventDefault();
      if (!busy && blocked === null) void propose();
    }}
  >
    <div class="hostport">
      <Field copy={copy.fields.host} required error={err('host')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            type="text"
            bind:value={host}
            placeholder="localhost"
            autocomplete="off"
            spellcheck="false"
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
      <Field copy={copy.fields.port} error={err('port')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            type="text"
            inputmode="numeric"
            bind:value={port}
            placeholder="5432"
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
    </div>

    <div class="form-row">
      <Field copy={copy.fields.database} required error={err('database')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            type="text"
            bind:value={database}
            placeholder="weather"
            autocomplete="off"
            spellcheck="false"
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
      <Field
        copy={copy.fields.user}
        required
        note={current?.connection.is_set ? copy.database.storedUser : undefined}
        error={err('user')}
      >
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            type="text"
            bind:value={user}
            placeholder="remoteweather"
            autocomplete="off"
            spellcheck="false"
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
    </div>

    <Field copy={copy.fields.password} required error={err('password')}>
      {#snippet children({ id, describedBy, invalid })}
        <input
          {id}
          class="w-md"
          type="password"
          bind:value={password}
          autocomplete="off"
          aria-describedby={describedBy}
          aria-invalid={invalid}
        />
      {/snippet}
    </Field>

    <Field copy={copy.fields.sslMode} required>
      {#snippet children({ id, describedBy })}
        <select {id} class="w-md" bind:value={sslMode} aria-describedby={describedBy}>
          {#each copy.database.sslModes as mode (mode.value)}
            <option value={mode.value}>{mode.label}</option>
          {/each}
        </select>
      {/snippet}
    </Field>

    {#if failure}
      <FailureNotice {failure} shown={["database", "host", "password", "port", "user"]} />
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
        <button class="btn btn-primary" type="submit" disabled={busy || blocked !== null}>
          {common.save}
        </button>
      </div>
      <div class="notes">
        {#if blocked}<p class="blocked">{blocked}</p>{/if}
      </div>
    {/if}
  </form>
</Section>

<style>
  .status {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    margin-bottom: var(--space-7);
  }
  .parts {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--rule);
  }
  .parts li {
    display: grid;
    grid-template-columns: 14rem minmax(0, 1fr);
    gap: var(--space-4);
    padding: var(--space-3) 0;
    border-bottom: 1px solid var(--rule);
  }
  .name {
    font-weight: 600;
  }
  .detail {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  details summary {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--link);
    cursor: pointer;
  }
  pre {
    margin: var(--space-2) 0 0;
    padding: var(--space-3);
    overflow-x: auto;
    font-family: var(--font-mono);
    font-size: 12px;
    background: var(--bg-sunk);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }

  .setup {
    max-width: var(--form-max);
    margin-bottom: var(--space-5);
  }
  .setup p {
    margin-top: var(--space-2);
    font-size: var(--text-sm);
    color: var(--ink-2);
  }

  .hostport {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 7rem;
    gap: var(--space-4);
  }
  .notes {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: calc(-1 * var(--space-3));
  }
  .blocked {
    font-size: var(--text-sm);
    color: var(--ink-2);
  }

  @media (max-width: 720px) {
    .parts li {
      grid-template-columns: 1fr;
      gap: 4px;
    }
  }
</style>
