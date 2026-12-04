<!--
  First-run claim: the only blocking step, since nothing else is reachable until there is
  an administrator. The setup code is long, so it is a plain input that normalises what a
  person types off a console (dashes, spaces, lower case).
-->
<script lang="ts">
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import { auth, common } from '$lib/copy';
  import { Field, Notice } from '$lib/ui';
  import { session } from '$lib/live/session.svelte';
  import { goto } from '$app/navigation';

  let code = $state('');
  let username = $state('');
  let password = $state('');
  let again = $state('');
  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);

  const minimum = $derived(session.policy?.minimum_characters ?? 12);

  /** Dashes, spaces and lower case are all things a person will type. None is an error. */
  function normalise(raw: string): string {
    return raw.replace(/[\s-]+/g, '').toUpperCase();
  }

  const mismatch = $derived(again.length > 0 && password !== again);
  const tooShort = $derived(password.length > 0 && password.length < minimum);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    failure = null;
    try {
      unwrap(
        await api.POST('/api/v1/auth/claim', {
          body: {
            setup_code: normalise(code),
            username,
            password,
            password_again: again
          }
        })
      );
      await session.load();
      await goto('/', { replaceState: true });
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:head><title>Set up · ModernWeather</title></svelte:head>

<main class="panel">
  {#if session.claimed}
    <h1>{auth.setup.claimed.heading}</h1>
    <p class="lede">{auth.setup.claimed.body}</p>
    <div class="actions">
      <a class="btn btn-primary" href="/sign-in">{common.signIn}</a>
    </div>
  {:else}
    <h1>{auth.setup.title}</h1>
    <p class="lede">{auth.setup.blurb}</p>

    <form class="form" onsubmit={submit}>
      <Field copy={auth.fields.setupCode} required error={failure?.fields.get('setup_code')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            bind:value={code}
            aria-describedby={describedBy}
            aria-invalid={invalid}
            autocomplete="off"
            class="code"
            spellcheck={false}
            autocapitalize="characters"
          />
        {/snippet}
      </Field>
      <Field copy={auth.fields.username} required error={failure?.fields.get('username')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            bind:value={username}
            aria-describedby={describedBy}
            aria-invalid={invalid}
            autocomplete="username"
          />
        {/snippet}
      </Field>
      <Field copy={auth.fields.password} required error={failure?.fields.get('password') ??
          (tooShort ? `At least ${minimum} characters.` : undefined)}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id} type="password"
            bind:value={password}
            aria-describedby={describedBy}
            aria-invalid={invalid}
            autocomplete="new-password"
          />
        {/snippet}
      </Field>
      <Field copy={auth.fields.passwordAgain} required error={failure?.fields.get('password_again') ??
          (mismatch ? 'The two passwords are different.' : undefined)}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id} type="password"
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

      <button class="btn btn-primary submit" type="submit" disabled={busy}>
        {busy ? auth.setup.creating : auth.setup.create}
      </button>
    </form>
  {/if}
</main>

<style>
  .panel {
    width: min(440px, 100%);
    padding: var(--space-6);
    background: var(--bg);
    border: 1px solid var(--rule);
    border-radius: 10px;
  }
  .lede {
    margin-top: var(--space-2);
    margin-bottom: var(--space-5);
    color: var(--ink-2);
  }
  .form {
    gap: var(--space-4);
  }
  .code {
    font-family: var(--font-mono);
    letter-spacing: 0.04em;
  }
  .submit {
    width: 100%;
    margin-top: var(--space-2);
  }
  @media (max-width: 480px) {
    .panel {
      padding: var(--space-5) var(--space-4);
    }
  }
</style>
