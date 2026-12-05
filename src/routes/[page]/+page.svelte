<script lang="ts">
  import { page } from '$app/state';
  const title = $derived((page.params.page ?? '').replace(/^./, (c) => c.toUpperCase()));
</script>

<header class="top"><h1 class="h20">{title}</h1></header>
<div class="content"><div class="page-in dim">Not built yet — see docs/IMPLEMENTATION_PLAN.md for the milestone.</div></div>
