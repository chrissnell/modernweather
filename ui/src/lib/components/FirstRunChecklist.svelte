<!--
  Getting started: a resumable checklist (not a wizard), because "readings are arriving"
  can take minutes. Collapses to one line once the required steps are done.
-->
<script lang="ts">
  import { auth } from '$lib/copy';
  import type { Step } from '$lib/live/firstrun';
  import { complete, current } from '$lib/live/firstrun';

  interface Props {
    steps: Step[];
    dismissed?: boolean;
    ondismiss?: () => void;
  }
  let { steps: list, dismissed = false, ondismiss }: Props = $props();

  const done = $derived(complete(list));
  const here = $derived(done ? null : current(list));
  const count = $derived(list.filter((s) => s.done).length);
</script>

{#if !(done && dismissed)}
  <section class="checklist" aria-labelledby="gs-h">
    <header>
      <h2 id="gs-h">{done ? auth.firstRun.collapsed : auth.firstRun.heading}</h2>
      <span class="dim">{count} of {list.length} done</span>
      {#if done && ondismiss}
        <button class="btn btn-quiet btn-sm" type="button" onclick={ondismiss}>{auth.firstRun.dismiss}</button>
      {/if}
    </header>
    {#if !done}
      <ol>
        {#each list as step, index (step.key)}
          <li class:done={step.done} class:here={step === here}>
            <span class="n" aria-hidden="true">
              {#if step.done}
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
              {:else}{index + 1}{/if}
            </span>
            <a href={step.href}>{step.label}</a>
            {#if step.done}
              <span class="visually-hidden">({auth.firstRun.done})</span>
            {:else if step.optional}
              <span class="tag">{auth.firstRun.optional}</span>
            {/if}
            {#if step === here}
              <a class="btn btn-primary btn-sm go" href={step.href}>Start</a>
            {/if}
          </li>
        {/each}
      </ol>
    {/if}
  </section>
{/if}

<style>
  .checklist {
    margin-bottom: var(--space-7);
  }
  header {
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
    min-height: 30px;
    padding-bottom: var(--space-2);
    border-bottom: 1px solid var(--rule-strong);
  }
  h2 {
    font-size: var(--text-sm);
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.07em;
  }
  header .btn {
    margin-left: auto;
  }
  ol {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: 44px;
    border-bottom: 1px solid var(--rule);
  }
  .n {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    border: 1.5px solid var(--field-border);
    font-size: 12px;
    font-weight: 700;
    color: var(--ink-2);
    flex: none;
  }
  .done .n {
    background: var(--ok);
    border-color: var(--ok);
    color: #fff;
  }
  .done a {
    color: var(--ink-2);
  }
  .here .n {
    border-color: var(--link);
    color: var(--link);
  }
  .here > a:not(.btn) {
    font-weight: 650;
  }
  .tag {
    font-size: var(--text-sm);
    color: var(--ink-3);
  }
  .go {
    margin-left: auto;
  }
</style>
