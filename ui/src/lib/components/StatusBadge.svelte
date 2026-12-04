<!-- A component's state as the server words it: mark + label, optional sentence. -->
<script lang="ts">
  import { Status } from '$lib/ui';
  import { spins } from '$lib/copy';
  import type { Schemas } from '$lib/api/client';

  interface Props {
    badge: Schemas['Badge'];
    state: string;
    /** Kept for callers; liveness is shown by the reading age beside it. */
    live?: boolean;
    sentence?: string;
  }
  let { badge, state, sentence }: Props = $props();
</script>

<Status tone={badge.tone} label={badge.label} {sentence} busy={spins(state)} />
