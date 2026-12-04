<!--
  Administrator: the password and the sessions are separate things. Every session can be
  signed out on its own, and changing the password signs out every other one.
-->
<script lang="ts">
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, system as copy } from '$lib/copy';
  import { ago, stamp } from '$lib/format';
  import { Dialog, Field, Notice, PageHeader, Section, Spinner, toast } from '$lib/ui';
  import { session } from '$lib/live/session.svelte';
  import { stream } from '$lib/sse/stream.svelte';

  let sessions = $state<Schemas['SessionView'][]>([]);
  let current = $state('');
  let next = $state('');
  let again = $state('');
  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let confirmAll = $state(false);

  const minimum = $derived(session.policy?.minimum_characters ?? 12);

  $effect(() => {
    void refresh();
  });

  // Separate from the password form's `failure`; `loaded` tells empty from not-yet-arrived.
  let sessionsError = $state<ReturnType<typeof asFailure> | null>(null);
  let loaded = $state(false);

  async function refresh() {
    try {
      sessions = unwrap(await api.GET('/api/v1/auth/sessions')).sessions;
      sessionsError = null;
    } catch (e) {
      sessionsError = asFailure(e);
    } finally {
      loaded = true;
    }
  }

  const mismatch = $derived(again.length > 0 && next !== again);
  const tooShort = $derived(next.length > 0 && next.length < minimum);

  async function change(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    failure = null;
    try {
      unwrap(
        await api.POST('/api/v1/auth/password', {
          body: { current_password: current, new_password: next, new_password_again: again }
        })
      );
      current = '';
      next = '';
      again = '';
      await refresh();
      toast(copy.administrator.passwordChanged, 'success');
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }

  async function revoke(id: string) {
    try {
      unwrap(await api.DELETE('/api/v1/auth/sessions/{id}', { params: { path: { id } } }));
      await refresh();
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    }
  }

  async function revokeAll() {
    confirmAll = false;
    try {
      unwrap(await api.DELETE('/api/v1/auth/sessions'));
      await session.load();
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    }
  }

  const err = (p: string) => failure?.fields.get(p);
</script>

<svelte:head><title>{copy.administrator.title} · RemoteWeather</title></svelte:head>

<PageHeader title={copy.administrator.title}>
  {#snippet status()}
    <p class="who">
      {copy.administrator.signedInAs} <strong>{session.username ?? common.unknown}</strong>
    </p>
  {/snippet}
</PageHeader>

<Section title={copy.administrator.changePassword} id="password">
  <form class="form" onsubmit={change}>
    <Field copy={copy.fields.currentPassword} required error={err('current_password')}>
      {#snippet children({ id, describedBy, invalid })}
        <input
          {id}
          class="w-md"
          type="password"
          bind:value={current}
          aria-describedby={describedBy}
          aria-invalid={invalid}
          autocomplete="current-password"
        />
      {/snippet}
    </Field>
    <Field copy={copy.fields.newPassword} required error={err('new_password') ?? (tooShort ? `At least ${minimum} characters.` : undefined)}>
      {#snippet children({ id, describedBy, invalid })}
        <input
          {id}
          class="w-md"
          type="password"
          bind:value={next}
          aria-describedby={describedBy}
          aria-invalid={invalid}
          autocomplete="new-password"
        />
      {/snippet}
    </Field>
    <Field copy={copy.fields.newPasswordAgain} required error={err('new_password_again') ??
        (mismatch ? 'The two passwords are different.' : undefined)}>
      {#snippet children({ id, describedBy, invalid })}
        <input
          {id}
          class="w-md"
          type="password"
          bind:value={again}
          aria-describedby={describedBy}
          aria-invalid={invalid}
          autocomplete="new-password"
        />
      {/snippet}
    </Field>
    {#if failure}
      <Notice tone="danger" role="alert" title={failure.summary} />
    {/if}
    <div class="actions">
      <button
        class="btn btn-primary"
        type="submit"
        disabled={busy || !current || !next || mismatch}
      >
        {busy ? common.saving : copy.administrator.changePassword}
      </button>
    </div>
  </form>
  <p class="dim recovery">
    {copy.administrator.recoveryNote} <code>{copy.administrator.recoveryCommand}</code>
  </p>
</Section>

<Section title={copy.administrator.sessionsHeading} id="sessions">
  {#snippet actions()}
    <button class="btn btn-sm" type="button" onclick={() => (confirmAll = true)}>
      {copy.administrator.signOutEverywhere}
    </button>
  {/snippet}
  {#if sessionsError}
    <Notice tone="danger" role="alert" title={sessionsError.summary}>
      {#snippet actions()}
        <button class="btn btn-sm" type="button" onclick={refresh}>{common.retry}</button>
      {/snippet}
    </Notice>
  {:else if !loaded}
    <p class="loading muted"><Spinner /> {common.loading}</p>
  {:else if sessions.length === 0}
    <p class="muted">{common.none}</p>
  {:else}
    <div class="scroll">
      <table class="table">
        <thead>
          <tr>
            <th>{copy.administrator.sessionColumns.created}</th>
            <th>{copy.administrator.sessionColumns.lastSeen}</th>
            <th>{copy.administrator.sessionColumns.from}</th>
            <th>{copy.administrator.sessionColumns.agent}</th>
            <th class="end"><span class="visually-hidden">Actions</span></th>
          </tr>
        </thead>
        <tbody>
          {#each sessions as s (s.id)}
            <tr>
              <td>
                {stamp(s.created_at)}
                {#if s.current}<span class="sub you">{copy.administrator.thisSession}</span>{/if}
              </td>
              <td>{ago(s.last_seen_at, stream.now)}</td>
              <td>{s.created_ip ?? common.unknown}</td>
              <td class="agent" title={s.user_agent ?? undefined}>{s.user_agent ?? common.unknown}</td>
              <td class="end">
                {#if !s.current}
                  <button class="btn btn-sm" type="button" onclick={() => revoke(s.id)}>
                    {copy.administrator.revoke}
                  </button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</Section>

<Dialog role="alertdialog" bind:open={confirmAll} title={copy.administrator.signOutEverywhereTitle}>
  <p>{copy.administrator.signOutEverywhereBody}</p>
  {#snippet actions()}
    <button class="btn" type="button" onclick={() => (confirmAll = false)}>{common.cancel}</button>
    <button class="btn btn-danger" type="button" onclick={revokeAll}>
      {copy.administrator.signOutEverywhere}
    </button>
  {/snippet}
</Dialog>

<style>
  .who {
    color: var(--ink-2);
  }
  .recovery {
    margin-top: var(--space-5);
  }
  .loading {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .you {
    color: var(--link);
    font-weight: 600;
  }
  .agent {
    max-width: 28ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-2);
  }
</style>
