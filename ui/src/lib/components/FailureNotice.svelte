<!--
  A refused save: the summary, plus every field error this page has no field for. The
  server checks the whole configuration on each save, so an error can belong to another
  page (a station's time zone refusing a database save); dropping it would leave only
  "That configuration cannot be used." with no way to act.
-->
<script lang="ts">
  import type { ApiFailure } from '$lib/api/client';
  import { Notice } from '$lib/ui';

  interface Props {
    failure: ApiFailure;
    /** Field paths this page renders inline next to their control. */
    shown?: readonly string[];
  }
  let { failure, shown = [] }: Props = $props();

  const others = $derived([...failure.fields].filter(([field]) => !shown.includes(field)));
</script>

<Notice tone="danger" role="alert" title={failure.summary}>
  {#if others.length > 0}
    <ul>
      {#each others as [field, message] (field)}
        <li>{message}</li>
      {/each}
    </ul>
  {/if}
</Notice>

<style>
  ul {
    margin: 0;
    padding-left: 1.1rem;
  }
</style>
