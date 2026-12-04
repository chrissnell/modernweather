<!--
  Sign in. Validated server-side only, with one message for a wrong username or password:
  saying which was wrong would tell anyone which usernames exist.
-->
<script lang="ts">
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import { auth, common } from '$lib/copy';
  import { Field, Notice } from '$lib/ui';
  import { session } from '$lib/live/session.svelte';
  import { goto } from '$app/navigation';

  let username = $state('');
  let password = $state('');
  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let warnings = $state<string[]>([]);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    failure = null;
    try {
      const signedIn = unwrap(
        await api.POST('/api/v1/auth/login', { body: { username, password } })
      );
      warnings = signedIn.warnings;
      await session.load();
      await goto('/', { replaceState: true });
    } catch (e) {
      const f = asFailure(e);
      // 401 and 422 both mean "those two do not match". 429 is the rate limiter, which
      // is worth saying differently because waiting is the fix.
      failure =
        f.status === 429
          ? { ...f, summary: auth.signIn.rateLimited }
          : { ...f, summary: auth.signIn.failed };
    } finally {
      busy = false;
    }
  }
</script>

<svelte:head><title>{auth.signIn.title} · ModernWeather</title></svelte:head>

<main class="panel">
  <p class="brand">ModernWeather</p>
  <h1>{auth.signIn.title}</h1>

  <form class="form" onsubmit={submit}>
    <Field copy={auth.fields.signInUsername} required>
      {#snippet children({ id })}
        <input {id} bind:value={username} autocomplete="username" />
      {/snippet}
    </Field>

    <Field copy={auth.fields.signInPassword} required>
      {#snippet children({ id })}
        <input {id} type="password" bind:value={password} autocomplete="current-password" />
      {/snippet}
    </Field>

    {#if failure}
      <Notice tone="danger" role="alert" title={failure.summary} />
    {/if}
    {#each warnings as warning (warning)}
      <Notice tone="warning">{warning}</Notice>
    {/each}

    <button
      class="btn btn-primary submit"
      type="submit"
      disabled={busy || !username || !password}
    >
      {busy ? auth.signIn.submitting : common.signIn}
    </button>
  </form>
</main>

<style>
  .panel {
    width: min(440px, 100%);
    padding: var(--space-6);
    background: var(--bg);
    border: 1px solid var(--rule);
    border-radius: 10px;
  }
  .brand {
    font-size: var(--text-sm);
    font-weight: 700;
    color: var(--ink-2);
    margin-bottom: var(--space-1);
  }
  h1 {
    margin-bottom: var(--space-5);
  }
  .form {
    gap: var(--space-4);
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
