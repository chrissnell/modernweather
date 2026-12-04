<!--
  A value to copy exactly (setup code, fingerprint). The clipboard API needs a secure
  context and this console is often on plain http, so the text stays selectable and the
  button says when copying is refused.
-->
<script lang="ts">
  import { common } from '$lib/copy';

  interface Props {
    value: string;
    label: string;
    groupsOf?: number;
  }
  let { value, label, groupsOf }: Props = $props();

  let copied = $state(false);
  let failed = $state(false);

  const shown = $derived.by(() => {
    if (!groupsOf) return value;
    return (value.match(new RegExp(`.{1,${groupsOf}}`, 'g')) ?? [value]).join(' ');
  });

  async function copy() {
    failed = false;
    try {
      await navigator.clipboard.writeText(value);
      copied = true;
      setTimeout(() => (copied = false), 2_000);
    } catch {
      failed = true;
    }
  }
</script>

<div class="copyfield">
  <code aria-label={label}>{shown}</code>
  <button class="btn btn-sm" type="button" onclick={copy} aria-label={`${common.copy} ${label}`}>
    {copied ? common.copied : common.copy}
  </button>
</div>
{#if failed}
  <p class="fallback">This browser blocks copying on an unencrypted connection. Select the text and copy it.</p>
{/if}

<style>
  .copyfield {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
  }
  code {
    user-select: all;
    padding: 6px 10px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg-sunk);
    letter-spacing: 0.04em;
    word-break: break-all;
  }
  .fallback {
    margin-top: var(--space-1);
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
</style>
