<!-- One diagnostic check as a row: name + what it checks, result, Run button, details. -->
<script lang="ts">
  import { common } from '$lib/copy';
  import { Status } from '$lib/ui';

  export type Outcome = 'idle' | 'running' | 'passed' | 'failed' | 'unavailable';

  interface Props {
    name: string;
    description: string;
    outcome: Outcome;
    message?: string;
    detail?: string;
    ran?: string;
    onrun?: () => void;
  }

  let { name, description, outcome, message, detail, ran, onrun }: Props = $props();
</script>

<div class="check">
  <div class="what">
    <h3>{name}</h3>
    <p class="desc">{description}</p>
  </div>
  <div class="result">
    {#if outcome === 'running'}
      <Status tone="info" label={common.testing} busy />
    {:else if outcome === 'passed'}
      <Status tone="success" label="Passed" />
    {:else if outcome === 'failed'}
      <Status tone="danger" label="Failed" />
    {:else if outcome === 'unavailable'}
      <Status tone="neutral" label="Not available" />
    {:else}
      <span class="dim">Not run yet</span>
    {/if}
    {#if message}<p class="message">{message}</p>{/if}
    {#if ran}<p class="dim">Last run {ran}</p>{/if}
    {#if detail}
      <details>
        <summary>{common.details}</summary>
        <pre>{detail}</pre>
      </details>
    {/if}
  </div>
  <div class="run">
    {#if onrun}
      <button class="btn btn-sm" type="button" onclick={onrun} disabled={outcome === 'running'}>
        {common.runNow}
      </button>
    {/if}
  </div>
</div>

<style>
  .check {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr) auto;
    gap: var(--space-5);
    padding: var(--space-4) 0;
    border-bottom: 1px solid var(--rule);
  }
  .desc {
    margin-top: 2px;
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .result {
    display: flex;
    flex-direction: column;
    gap: 4px;
    align-items: flex-start;
    min-width: 0;
  }
  .message {
    color: var(--ink-2);
  }
  summary {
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
    max-width: 100%;
  }
  @media (max-width: 720px) {
    .check {
      grid-template-columns: 1fr auto;
    }
    .result {
      grid-column: 1 / -1;
      grid-row: 2;
    }
  }
</style>
