<script lang="ts">
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import Icon from '#lib/components/Icon.svelte';
  import TagModel from '#lib/components/TagModel.svelte';
  import KeySetup from '#lib/components/KeySetup.svelte';
  import { mockDeviceTest, mockFindBackup } from '#lib/mock/devices';
  import { devices } from '#lib/devices.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { inTauri, isWeb, onboardingDone, deviceTest, deviceFindWaBackup, type PhoneTest, type WaBackupFound, type WaKeyState } from '#lib/api';

  const steps = [
    { id: 'start', name: 'Start' },
    { id: 'phone', name: 'Phone' },
    { id: 'key', name: 'WhatsApp key' },
    { id: 'store', name: 'Keep the key' },
    { id: 'sync', name: 'First sync' },
    { id: 'find', name: 'Find pictures' }
  ] as const;
  // The step is in the address, so other pages can link to one and Back works.
  const at = $derived(Math.max(0, steps.findIndex((s) => s.id === page.url.searchParams.get('step'))));
  const step = $derived(steps[at].id);
  let box = $state<HTMLElement>();
  const go = async (i: number) => { await goto(`/welcome?step=${steps[i].id}`, {}); box?.scrollTo(0, 0); };
  async function leave(to: string) { if (inTauri && !isWeb) { try { await onboardingDone(); } catch { /* it may open once more */ } } await goto(to); }

  let brand = $state<'pixel' | 'samsung' | 'other'>('pixel');
  const build = $derived({ pixel: 'Settings → About phone → Build number', samsung: 'Settings → About phone → Software information → Build number', other: 'Settings → About phone → Build number' }[brand]);
  const debug = $derived({ pixel: 'Settings → System → Developer options', samsung: 'Settings → Developer options, at the very bottom', other: 'Settings → System → Developer options' }[brand]);

  const all = $derived(devices.view.devices);
  const plugged = $derived(all.filter((d) => d.state !== 'disconnected'));
  const mine = $derived(all.filter((d) => d.sourceId !== null));
  let names = $state<Record<string, string>>({});
  let picked = $state<number | null>(null);
  const current = $derived(mine.find((d) => d.sourceId === picked) ?? mine.find((d) => d.state === 'ready') ?? mine[0] ?? null);
  let place = $state<WaKeyState['place']>(null);
  const progress = $derived(current?.sourceId != null ? devices.progress(current.sourceId) : null);
  const outcome = $derived(current?.sourceId != null ? devices.outcomes[current.sourceId] : undefined);
  // Tests: each tries the real thing and changes nothing.
  let phoneTests = $state<Record<number, { busy?: boolean; result?: PhoneTest; error?: string }>>({});
  async function testPhone(id: number) {
    phoneTests[id] = { busy: true };
    try { phoneTests[id] = { result: await (inTauri ? deviceTest(id) : mockDeviceTest(id)) }; } catch (e) { phoneTests[id] = { error: String(e) }; }
  }
  let backupTest = $state<{ id: number; busy?: boolean; found?: WaBackupFound | null; error?: string } | null>(null);
  async function testBackup(id: number) {
    backupTest = { id, busy: true };
    let r: typeof backupTest;
    try { r = { id, found: await (inTauri ? deviceFindWaBackup(id) : mockFindBackup(id)) }; } catch (e) { r = { id, error: String(e) }; }
    if (backupTest?.id === id) backupTest = r;
  }
  const when = (t: number) => new Date(t * 1000).toLocaleString('en', { dateStyle: 'medium', timeStyle: 'short' });
  const n = (v: number) => v.toLocaleString('en');
</script>

{#snippet choosePhone()}
  {#if mine.length > 1}
    <label class="fx ai g8 t12 dim">Phone
      <select class="inp" style="width:auto" value={current?.sourceId} onchange={(e) => (picked = Number(e.currentTarget.value))}>{#each mine as d (d.sourceId)}<option value={d.sourceId}>{d.name}</option>{/each}</select>
    </label>
  {/if}
{/snippet}

<header class="top">
  <div class="ttl"><h1 class="h20">Setup guide</h1></div>
  <div class="grow"></div>
  <button class="btn ghost" onclick={() => leave('/')}>{at === 0 ? 'Skip for now' : 'Close'}</button>
</header>

<div class="content">
  <div class="scr" bind:this={box}>
    <div class="wrap2">
      <nav aria-label="Steps"><ol class="steps">
        {#each steps as s, i (s.id)}<li><button class:on={i === at} class:past={i < at} aria-current={i === at ? 'step' : undefined} onclick={() => go(i)}><i>{i + 1}</i><span>{s.name}</span></button></li>{/each}
      </ol></nav>

      {#if step === 'start'}
        <h2>Bring your photos together</h2>
        <p>This app copies photos and videos into one library on this computer. It only reads from your phone and folders: nothing there is changed or deleted, and nothing is uploaded.</p>
        <div class="ways">
          <button class="way pri" onclick={() => go(1)}><Icon name="phone" size="xl" /><b>Android phone and WhatsApp</b><span class="dim t12">Camera photos, and WhatsApp media sorted by chat. This guide covers it, in about ten minutes.</span></button>
          <button class="way" disabled={!inTauri || isWeb} onclick={async () => { await leave('/'); void jobs.importFolder(); }}><Icon name="grid" size="xl" /><b>A folder on this computer</b><span class="dim t12">Any photos and videos: from a camera, an old computer, a disk or a download. Subfolders are included, and the originals stay where they are.</span></button>
          <button class="way" onclick={() => leave('/devices')}><Icon name="map" size="xl" /><b>Google Photos</b><span class="dim t12">From a Google Takeout export.</span></button>
        </div>
        <p class="dim t12">You can do all of them, in any order, and come back to this guide from Settings. To search photos by what is in them, <button class="lnk" onclick={() => go(5)}>add the search model</button>.</p>

      {:else if step === 'phone'}
        <h2>Connect the phone</h2>
        <p>USB debugging lets this computer read files from the phone over the cable. It is the fastest way and also reaches the SD card.</p>
        {#if devices.loaded && devices.view.adb === null}
          <div class="note warn"><b>The adb tool is missing on this computer.</b> USB debugging needs it. On Debian or Ubuntu: <code>sudo apt install adb</code>. On Fedora: <code>sudo dnf install android-tools</code>. On a Mac: <code>brew install android-platform-tools</code>.</div>
        {/if}
        <div class="seg sm" role="group" aria-label="Kind of phone">
          <button class:on={brand === 'pixel'} aria-pressed={brand === 'pixel'} onclick={() => (brand = 'pixel')}>Pixel</button>
          <button class:on={brand === 'samsung'} aria-pressed={brand === 'samsung'} onclick={() => (brand = 'samsung')}>Samsung</button>
          <button class:on={brand === 'other'} aria-pressed={brand === 'other'} onclick={() => (brand = 'other')}>Other</button>
        </div>
        <ol class="do">
          <li>On the phone, open <b>{build}</b>.</li>
          <li>Tap <b>Build number</b> seven times. Enter your PIN if asked, until it says “You are now a developer!”</li>
          <li>Open <b>{debug}</b> and switch on <b>USB debugging</b>.</li>
          <li>Connect the phone with a USB cable and unlock it.</li>
          <li>The phone asks “Allow USB debugging?” Tick <b>Always allow from this computer</b> and tap <b>Allow</b>.</li>
        </ol>
        {#if brand === 'samsung'}<div class="note"><b>USB debugging greyed out?</b> Samsung’s Auto Blocker switches it off. Turn that off under Settings → Security and privacy → Auto Blocker. It also protects against harmful USB devices, so turn it back on when you are done syncing.</div>{/if}
        {#if brand === 'other'}<div class="note">Names differ between makers. Searching the phone’s settings for “build number” and then “USB debugging” finds both.</div>{/if}

        <h3>This computer sees</h3>
        <div class="card pad" aria-live="polite">
          {#if !plugged.length}
            <div class="fx ai g8 dim"><span class="spin"></span>No phone yet. It appears here by itself.</div>
            <p class="dim t12" style="margin:8px 0 0">Nothing after a minute? Try another cable (some only charge) or another USB port, and keep the phone unlocked.</p>
          {/if}
          {#each plugged as d (d.serial)}
            <div class="prow">
              <i class="dot {d.state === 'ready' ? 'ok' : 'warn'}"></i>
              <div class="grow"><b>{d.name}</b>
                <div class="dim t12">{d.state === 'unauthorized' ? 'Unlock the phone and tap Allow on its USB debugging prompt.' : d.state !== 'ready' ? 'Not responding. Unplug it and plug it in again.' : d.transport === 'mtp' ? 'Connected through file transfer: slower, and without the SD card.' : 'Connected through USB debugging.'}</div></div>
              {#if d.registered}
                {#if d.state === 'ready' && d.sourceId !== null}<button class="btn" disabled={phoneTests[d.sourceId]?.busy || devices.syncing} onclick={() => testPhone(d.sourceId!)}>{phoneTests[d.sourceId]?.busy ? 'Testing…' : 'Test connection'}</button>{/if}
              {:else if d.state === 'ready'}
                <form class="fx ai g8" onsubmit={(e) => { e.preventDefault(); void devices.register(d, names[d.serial] || d.name); }}>
                  <input class="inp" style="width:170px" placeholder={d.name} bind:value={names[d.serial]} aria-label="Name for this phone" /><button class="btn pri" type="submit">Set up</button>
                </form>
              {/if}
              {#if d.sourceId !== null && phoneTests[d.sourceId]}
                {@const t = phoneTests[d.sourceId]}
                <div class="res t12">
                  {#if t.busy}<span class="fx ai g8 dim"><span class="spin"></span>Looking into the phone’s folders and copying one file as a test…</span>
                  {:else if t.error}<span style="color:var(--danger)">{t.error}</span>
                  {:else if t.result}
                    {#if t.result.read}<b style="color:var(--success)">✓ Files can be read from this phone.</b>
                    {:else if t.result.read === null}<b style="color:var(--warning)">The phone answers, but the chosen folders hold no files.</b>
                    {:else}<b style="color:var(--danger)">A test file did not arrive whole. Try another cable or port.</b>{/if}
                    <ul>{#each t.result.roots as r (r.path)}<li>{r.label}: {r.missing ? 'not on this phone, will be skipped' : `${n(r.files)} ${r.files === 1 ? 'file' : 'files'}`}</li>{/each}</ul>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
          {#if devices.error}<p class="t12" style="color:var(--danger)" role="alert">{devices.error}</p>{/if}
        </div>
        <details><summary>I would rather not use USB debugging</summary><p class="dim">On Linux, plug the phone in, unlock it, open the USB notification on the phone and choose <b>File transfer</b>. It works without any other setting, but is slower and leaves out the SD card.</p></details>
        <details><summary>Is USB debugging safe?</summary><p class="dim">A computer gets in only after you tap Allow on the unlocked phone. You can switch USB debugging off between syncs; “Revoke USB debugging authorizations” in the same menu makes the phone forget every computer.</p></details>

      {:else if step === 'key'}
        <h2>Create the WhatsApp backup key</h2>
        <p>Photos from WhatsApp are copied without any key. The key is for sorting them: which chat a file belongs to is written only in WhatsApp’s own encrypted backup. Without WhatsApp, or without wanting that, <button class="lnk" onclick={() => go(4)}>go straight to the first sync</button>.</p>
        <ol class="do">
          <li>In WhatsApp on the phone, open <b>Settings → Chats → Chat backup</b>.</li>
          <li>Tap <b>End-to-end encrypted backup</b> and follow the prompts to turn it on.</li>
          <li>When WhatsApp offers a passkey or a password, tap <b>More options</b> and choose the <b>64-digit encryption key</b>. A passkey or a password will not work here.</li>
          <li>WhatsApp shows 64 digits and letters. Keep them somewhere safe right away: <b>a password manager</b>, or on paper.</li>
          <li>Confirm in WhatsApp that you saved the key.</li>
          <li>Back on <b>Chat backup</b>, tap <b>Back up</b> and wait until it is done. Only a backup made after this point opens with the new key.</li>
        </ol>
        {#if current}
          {@const ready = current.state === 'ready'}
          {@const t = backupTest?.id === current.sourceId ? backupTest : null}
          <div class="card pad fx col" style="gap:10px" aria-live="polite">
            {@render choosePhone()}
            <div class="fx ai g12 wrap"><button class="btn" disabled={!ready || t?.busy} onclick={() => testBackup(current.sourceId!)}>{t?.busy ? 'Looking…' : 'Test: find the backup'}</button><span class="dim t12">{ready ? `Checks that ${current.name} has an encrypted WhatsApp backup.` : `Connect ${current.name} to test this.`}</span></div>
            {#if t?.error}<span class="t12" style="color:var(--danger)">{t.error}</span>
            {:else if t && !t.busy && !t.found}<span class="t12" style="color:var(--danger)">No WhatsApp backup on this phone yet. Tap <b>Back up</b> in WhatsApp (step 6) and test again.</span>
            {:else if t?.found && !t.found.endToEnd}<span class="t12" style="color:var(--danger)">The newest backup, from {when(t.found.modified)}, is not end-to-end encrypted. Turn that on (step 2), tap <b>Back up</b> and test again.</span>
            {:else if t?.found}<span class="t12"><b style="color:var(--success)">✓ End-to-end encrypted backup from {when(t.found.modified)}.</b> It should be from after you made the key. Whether the key fits is tested in the next step.</span>{/if}
          </div>
        {/if}
        <div class="note warn"><b>Do not lose this key.</b> WhatsApp needs it to restore your chats on a new phone, and can neither show you a lost key nor reset it. This app is not a safe place for your only copy: it never shows the key again.</div>
        <details><summary>Encrypted backup is already on, with a passkey or password</summary><p class="dim">Open <b>End-to-end encrypted backup</b>, tap <b>Turn off</b> and confirm, then turn it on again with the 64-digit key. Keep the old passkey or password for backups made before the change.</p></details>
        <details><summary>I have a key but cannot find it any more</summary><p class="dim">Turn encrypted backup off and on again: WhatsApp makes a new key. Then make a new backup, and enter the new key here.</p></details>
        <p class="faint t12">Menu names can differ a little between WhatsApp versions. Source: WhatsApp Help Center, “About end-to-end encrypted backup”.</p>

      {:else if step === 'store'}
        <h2>Keep the key</h2>
        <p>The app needs the key each time it sorts new WhatsApp files. Choose where it gets it from:</p>
        <ul class="do">
          <li><b>This computer</b> saves it in the system’s keychain, encrypted and unlocked with your login. Nothing else to install.</li>
          <li><b>1Password</b> leaves it in your vault and reads it from there. Good if you use 1Password already.</li>
        </ul>
        {#if current}
          <div class="card pad fx col" style="gap:12px">
            {#if mine.length > 1}{@render choosePhone()}<span class="faint t12">Every phone has its own key.</span>{:else}<b>{current.name}</b>{/if}
            <KeySetup sourceId={current.sourceId} bind:place guide={false} />
          </div>
        {:else}
          <div class="note">The key belongs to a phone, and none is set up yet. <button class="lnk" onclick={() => go(1)}>Connect the phone first</button>.</div>
        {/if}
        <details><summary>Getting the key from the phone to this computer</summary><p class="dim">Easiest through a password manager that runs on both. Typing it works too: you are told how many characters are in, and which cannot be right. Avoid sending it to yourself in a chat or by email.</p></details>

      {:else if step === 'find'}
        <h2>Find pictures by what is in them</h2>
        <p>Optional. A small image model (CLIP) tags each picture in plain words, like “beach” or “dog”, and lets you search for things such as “birthday cake”. It runs on this computer; no photo is uploaded.</p>
        <div class="card pad"><TagModel /></div>
        <p class="dim t12">Looking at a large library takes a while the first time. You can stop it and carry on later, here or in Settings.</p>
        <h3>People</h3>
        <p>Finding faces needs no download. <button class="lnk" onclick={() => leave('/people')}>Open People</button> and choose <b>Scan for faces</b> when you want it.</p>

      {:else}
        <h2>First sync</h2>
        {#if !current}
          <div class="note">No phone is set up yet. <button class="lnk" onclick={() => go(1)}>Connect the phone</button>.</div>
        {:else}
          <p>Syncing copies new photos and videos, then the WhatsApp backup, and sorts what it can into chats. It starts only when you say so, now and later: plugging in a phone never starts anything.</p>
          {@render choosePhone()}
          <div class="card pad fx col" style="gap:12px">
            <b>{current.name}</b>
            <div class="fx wrap g8" role="group" aria-label="Folders to copy">
              {#each current.roots as r (r.id)}
                <button class="chip" class:on={r.enabled} aria-pressed={r.enabled} title={r.path} disabled={devices.syncing} onclick={() => devices.setRoots(current.sourceId!, current.roots.map((x) => (x.id === r.id ? { ...x, enabled: !x.enabled } : x)))}>{#if r.enabled}<Icon name="check" />{/if}{r.label}</button>
              {/each}
            </div>
            {#if progress}
              <span class="fx ai g8"><span class="spin"></span>{progress.total ? `Copying ${n(progress.done)} of ${n(progress.total)}` : 'Looking at what is on the phone…'}</span>
              <div class="prog"><i style="width:{progress.total ? (progress.done / progress.total) * 100 : 3}%"></i></div>
              <span class="dim t12">You can leave this page; it carries on.</span>
            {:else if outcome?.error}
              <span style="color:var(--danger)" role="alert">{outcome.error}</span>
            {:else if outcome?.summary}
              <span style="color:var(--success)">✓ {outcome.cancelled ? 'Stopped' : 'Done'}: {n(outcome.summary.newAssets)} new, {n(outcome.summary.alreadyInLibrary)} already in the library.</span>
              {#if outcome.summary.whatsappMatch}<span class="dim t12">{n(outcome.summary.whatsappMatch.matched + outcome.summary.whatsappMatch.matchedByName)} WhatsApp items sorted into chats.</span>
              {:else if outcome.summary.whatsappMatchError}<span class="t12" style="color:var(--warning)">{outcome.summary.whatsappMatchError}</span>{/if}
            {/if}
            {#if devices.error}<span class="t12" style="color:var(--danger)" role="alert">{devices.error}</span>{/if}
            {#if !progress && !outcome?.summary}
              <div class="fx ai g8"><button class="btn pri" disabled={current.state !== 'ready' || devices.syncing || !current.roots.some((r) => r.enabled)} onclick={() => devices.sync(current.sourceId!)}>Sync this phone</button>
                <span class="dim t12">{current.state !== 'ready' ? 'Connect and unlock the phone.' : !current.roots.some((r) => r.enabled) ? 'Choose at least one folder.' : 'The first time can take a while.'}</span></div>
            {/if}
          </div>
          <p class="dim t12">Files newer than WhatsApp’s last backup stay under “Unsorted” in Chats until WhatsApp has made a newer one, which it does every night by default.</p>
        {/if}
      {/if}

      <div class="fx ai g8 ft">
        {#if at > 0}<button class="btn" onclick={() => go(at - 1)}>Back</button>{/if}
        <div class="grow"></div>
        {#if step === 'store' && current && !place}<span class="faint t12">You can add the key later, under Devices.</span>{/if}
        {#if at < steps.length - 1}<button class="btn pri" onclick={() => go(at + 1)}>{step === 'store' && !place ? 'Continue without a key' : 'Continue'}</button>
        {:else}<button class="btn pri" onclick={() => leave('/')}>Open the library</button>{/if}
      </div>
    </div>
  </div>
</div>

<style>
  .scr { position: absolute; inset: 0; overflow-y: auto; }
  .wrap2 { max-width: 680px; margin: 0 auto; padding: 24px 28px 64px; display: flex; flex-direction: column; align-items: stretch; gap: 16px; line-height: 1.55; }
  .wrap2 > .seg { align-self: flex-start; }
  h2 { font: 400 28px/1.2 var(--serif); margin: 8px 0 0; }
  h3 { font: 600 13px/1.3 var(--ui); margin: 8px 0 -6px; }
  p { margin: 0; }
  .steps { display: flex; gap: 4px; list-style: none; margin: 0; padding: 0; }
  .steps li { flex: 1; min-width: 0; }
  .steps button { width: 100%; display: flex; align-items: center; gap: 6px; padding: 8px 0 0; background: none; border: 0; border-top: 3px solid var(--surface-3); color: var(--text-dim); font: inherit; font-size: 12px; text-align: left; cursor: pointer; }
  .steps button.past { border-top-color: var(--accent-soft); }
  .steps button.on { border-top-color: var(--accent); color: var(--text); }
  .steps i { font-style: normal; font-variant-numeric: tabular-nums; }
  .do { margin: 0; padding-left: 22px; display: flex; flex-direction: column; gap: 8px; }
  ol.do { list-style: decimal; } ul.do { list-style: disc; }
  .do li::marker { color: var(--text-dim); }
  .note { padding: 12px 14px; border-radius: var(--r-card); background: var(--surface-2); border: 1px solid var(--border); }
  .note.warn { background: var(--warn-soft); border-color: transparent; }
  .ways { display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; }
  .way { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; text-align: left; padding: 16px; border-radius: var(--r-card); background: var(--surface-1); border: 1px solid var(--border); color: inherit; font: inherit; cursor: pointer; }
  .way.pri { border-color: var(--accent); }
  .way:hover:not(:disabled) { background: var(--surface-2); }
  .way:disabled { opacity: .6; cursor: default; }
  .prow { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
  .res { flex-basis: 100%; } .res ul { margin: 4px 0 0; padding-left: 18px; list-style: disc; }
  .prow + .prow { margin-top: 12px; padding-top: 12px; border-top: 1px solid var(--border); }
  details summary { cursor: pointer; } details p { margin: 6px 0 0 16px; }
  .lnk { background: none; border: 0; padding: 0; color: var(--accent-text); cursor: pointer; font: inherit; text-decoration: underline; }
  code { font-family: ui-monospace, Menlo, monospace; background: var(--surface-2); padding: 1px 5px; border-radius: 4px; }
  .ft { margin-top: 8px; padding-top: 16px; border-top: 1px solid var(--border); }
  @media (max-width: 760px) { .ways { grid-template-columns: 1fr; } .wrap2 { padding: 16px 16px 40px; } .steps span { display: none; } }
</style>
