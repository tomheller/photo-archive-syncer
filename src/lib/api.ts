// Thin wrapper over the Rust commands. In a plain browser (npm run dev) there is no backend: callers fall back to mock data.
import { invoke as tauriInvoke } from '@tauri-apps/api/core';
import { listen as tauriListen, type UnlistenFn } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';

/** Served by the app's own web server to a browser on the network (the page is marked by the server). */
export const isWeb = typeof window !== 'undefined' && (window as unknown as { __PAS_WEB__?: boolean }).__PAS_WEB__ === true;
/** There is a real backend, in the desktop window or behind the web server; otherwise the pages show mock data. */
export const inTauri = isWeb || (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window);

async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (!isWeb) return tauriInvoke<T>(cmd, args);
  const r = await fetch(`/api/invoke/${cmd}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(args) });
  if (!r.ok) throw await r.text(); // like the desktop IPC, which rejects with the message
  return (await r.json()) as T;
}

// One shared stream of server events for the web version.
let source: EventSource | null = null;
const handlers = new Map<string, Set<(payload: unknown) => void>>();
function webListen<T>(name: string, cb: (e: { payload: T }) => void): Promise<UnlistenFn> {
  source ??= new EventSource('/api/events');
  const h = (p: unknown) => cb({ payload: p as T });
  if (!handlers.has(name)) {
    handlers.set(name, new Set());
    source.addEventListener(name, (ev) => { let p: unknown = null; try { p = JSON.parse((ev as MessageEvent).data); } catch { /* no payload */ } handlers.get(name)?.forEach((f) => f(p)); });
  }
  handlers.get(name)!.add(h);
  return Promise.resolve(() => void handlers.get(name)?.delete(h));
}
const listen = <T>(name: string, cb: (e: { payload: T }) => void): Promise<UnlistenFn> => (isWeb ? webListen<T>(name, cb) : tauriListen<T>(name, cb));

export type Granularity = 'year' | 'month' | 'day';
export type Filter = {
  favoritesOnly?: boolean; kind?: 'photo' | 'video'; hasLocation?: boolean;
  trashed?: boolean; hideWhatsapp?: boolean; hideGraphics?: boolean; cleanup?: string; personIds?: number[]; year?: number; month?: number; day?: number; tags?: string[]; onlyIds?: number[]; albumId?: number; bbox?: [number, number, number, number]; place?: string; text?: string[]; sourceId?: number; stackDuplicates?: boolean;
  tripId?: number; hideInferred?: boolean; personId?: number; chatId?: number; unsorted?: boolean; direction?: 'sent' | 'received'; phoneId?: number;
};
export type SourceInfo = { id: number; kind: string; name: string; owner: string | null; items: number };
/** One WhatsApp copy of an item: who sent or received it (owner = whose phone). */
export type WaDir = { direction: 'sent' | 'received'; owner: string | null };
export type TrashStats = { count: number; bytes: number };
export type Section = { key: string; photos: number; videos: number; offsetIndex: number };
export type Item = {
  id: number; kind: 'photo' | 'video'; favorite: boolean; hasThumb: boolean;
  width: number | null; height: number | null; durationMs: number | null; takenAtUtc: number; utcOffsetMin: number;
  /** Open duplicate group this entry stands for, and how many live copies it holds (stack of 2+). */
  stackId?: number | null; stackCount?: number;
  /** In a trip view: attached by date only, no location of its own. */
  inferred?: boolean;
  /** Has a copy from a WhatsApp folder, and the chat it belongs to if known. */
  whatsapp?: boolean; chat?: string | null; waDirs?: WaDir[];
  /** Browser-only placeholder fill (mock data). */
  bg?: string;
};
export type Detail = {
  id: number; kind: 'photo' | 'video'; path: string; sizeBytes: number; width: number | null; height: number | null;
  durationMs: number | null; takenAtUtc: number; utcOffsetMin: number; takenAtSource: string;
  lat: number | null; lon: number | null; cameraMake: string | null; cameraModel: string | null; place?: string | null; albums?: { id: number; name: string }[]; shooting?: [string, string][]; favorite: boolean;
  occurrences: { sourceKind: string; sourceName: string; sourcePath: string; chat?: string | null; chatId?: number | null; whatsapp?: boolean; direction?: 'sent' | 'received' | null; owner?: string | null }[];
  trip?: { id: number; name: string } | null;
  people?: { id: number; name: string | null; face: FaceRef }[];
  tags?: string[];
  weakTags?: string[];
  scanned?: boolean;
  mediaClass?: 'gif' | 'sticker' | 'screenshot' | 'meme' | null;
};
export type Summary = {
  discovered: number; skippedUnchanged: number; newAssets: number; alreadyInLibrary: number;
  thumbFailures: number; failed: number; errors: string[]; cancelled: boolean;
  /** Left out because they were deleted permanently before. */
  skippedRemoved?: number;
};
export type FaceScanSummary = { scanned: number; faces: number; people: number };
export type HealthProblem = { id: number; path: string; problem: 'missing' | 'changed' | 'unreadable' };
export type HealthReport = { checked: number; bytes: number; missing: number; changed: number; unreadable: number; thumbsMissing: number; at: number; problems: HealthProblem[]; cancelled: boolean };
export type TagsStatus = { installed: boolean; embedded: number; total: number; dir: string; auto: boolean };
export type ExportSummary = { files: number; bytes: number; missing: number; path: string };
export type ScanSummary = { hashed: number; groups: number; exact: number; very: number; similar: number; reclaimableBytes: number; cancelled: boolean };
export type JobEvent = {
  id: number; kind: 'import_folder' | 'dup_scan' | 'device_sync' | 'takeout_import' | string; state: 'running' | 'done' | 'failed' | 'cancelled';
  done: number; total: number; summary: (Summary & ScanSummary & FaceScanSummary & ExportSummary & HealthReport & RestoreSummary & { tagged: number }) | null; error: string | null;
};

export type TripCard = {
  id: number; name: string; startUtc: number; endUtc: number; utcOffsetMin: number; auto: boolean; locked: boolean; reviewed: boolean;
  items: number; photos: number; videos: number; dayCount: number; inferred: number; places: string[];
  coverId: number | null; centerLat: number | null; centerLon: number | null;
};
export type TripDay = { date: string; place: string | null; items: number; lat: number | null; lon: number | null };
export type TripDetail = TripCard & { days: TripDay[] };
export type TripsOverview = { trips: TripCard[]; unreviewed: number };
export type TripSettings = { homes: { lat: number; lon: number }[]; homesAuto: boolean; minKm: number; gapHours: number; homeNames: string[] };
export type DetectSummary = { trips: number; newTrips: number; homeFound: boolean };

export type DeviceRoot = { id: string; label: string; path: string; enabled: boolean };
export type DeviceInfo = {
  /** How it is connected now: USB debugging (adb) or plain file transfer (mtp). */
  transport?: 'adb' | 'mtp' | null;
  lastTransport?: 'adb' | 'mtp' | null;
  since: number | null; suggestedSince: number | null;
  sourceId: number | null; serial: string; model: string | null; name: string; owner: string | null;
  state: 'ready' | 'unauthorized' | 'offline' | 'disconnected' | string;
  registered: boolean; lastSyncAt: number | null; items: number; roots: DeviceRoot[];
};
export type DevicesView = { adb: string | null; devices: DeviceInfo[] };
export type WaDbReport = { name: string; localPath: string; remoteMtime: number; size: number; pulled: boolean };
export type SyncSummary = Summary & { roots: { label: string; path: string; files: number; missing: boolean }[]; skippedOlder: number; cutoff: number | null; whatsappDb: WaDbReport | null; whatsappMatch?: ResolveSummary; whatsappMatchError?: string };

export type InboxItem = { name: string; kind: 'zip' | 'folder'; size: number; mtime: number; ready: boolean; imported: boolean };
export type TakeoutStatus = { inbox: string; exists: boolean; autoImport: boolean; items: InboxItem[]; lastImportAt: number | null; itemsImported: number };
export type TakeoutSummary = Summary & { archives: number; withSidecar: number; withoutSidecar: number; skippedTrash: number; favorites: number };

export type ChatCard = { id: number; name: string; alias: string | null; isGroup: boolean; items: number; latestUtc: number | null; coverId: number | null; hidden?: boolean; phones: string[] };
export type ChatsOverview = { chats: ChatCard[]; unsorted: { items: number; covers: number[] }; whatsappItems: number };
export type ResolveSummary = { matched: number; matchedByName: number; ambiguous: number; stillUnsorted: number; chatsCreated: number; backupModified: number | null; forwardColumn?: string | null; forwarded?: number; forwardHint?: string[] };

export type Tier = 'exact' | 'very' | 'similar';
export type DupMember = {
  assetId: number; width: number | null; height: number | null; sizeBytes: number; isPrimary: boolean; hasLocation: boolean;
  favorite: boolean; takenAtUtc: number; utcOffsetMin: number; hasThumb: boolean; sources: string[];
  /** Browser-only placeholder fill (mock data). */
  bg?: string;
};
export type DupGroup = { id: number; tier: Tier; status: string; members: DupMember[]; reclaimableBytes: number; newestTaken: number; reason: string };
export type DupOverview = { counts: { exact: number; very: number; similar: number }; reclaimableBytes: number; lastScan: number | null; groups: DupGroup[] };
export type Sensitivity = 'strict' | 'normal' | 'loose';

export const mediaUrl = (id: number) => (isWeb ? `/media/${id}` : `media://localhost/${id}`);
export const thumbUrl = (id: number, size: 256 | 1024 = 256) => (isWeb ? `/thumb/${size}/${id}` : `thumb://localhost/${size}/${id}`);

export const getSections = (granularity: Granularity, filter: Filter = {}) =>
  invoke<Section[]>('get_sections', { granularity, filter });
export const getItems = (offset: number, limit: number, filter: Filter = {}) =>
  invoke<Item[]>('get_items', { offset, limit, filter });
export const getDetail = (id: number) => invoke<Detail>('get_item_detail', { id });
/** Makes a playable H.264 copy of a video this viewer cannot decode; it is then served at `mediaUrl(id) + '/web'`. */
export const videoPrepare = (id: number) => invoke<void>('video_prepare', { id });
export const setFavorite = (ids: number[], favorite: boolean) => invoke<number>('set_favorite', { ids, favorite });
export type GuessedItem = {
  id: number; kind: 'photo' | 'video'; hasThumb: boolean; name: string; takenAtUtc: number; utcOffsetMin: number;
  source: 'mtime' | 'filename' | 'video_meta'; folder: string | null; bg?: string;
};
export type GuessedOverview = { items: GuessedItem[]; mtime: number; filename: number; videoMeta: number };
export const datesGuessed = () => invoke<GuessedOverview>('dates_guessed');
/** `local` = `YYYY-MM-DDTHH:MM` in this computer's zone; none = the date as it is is right. */
export const datesSet = (ids: number[], local?: string) => invoke<number>('dates_set', { ids, local: local ?? null });

export type FaceRef = { id: number; assetId: number; x: number; y: number; w: number; h: number; imgW: number; imgH: number; takenAtUtc: number; utcOffsetMin: number };
export type PersonCard = { id: number; name: string | null; faces: number; photos: number; cover: FaceRef | null };
export type PeopleOverview = { people: PersonCard[]; pending: number; scanned: number; singles: number; faces: number; consent: boolean };
export type PersonDetail = PersonCard & {
  shown: FaceRef[]; offset: number; firstUtc: number | null; lastUtc: number | null; years: { year: number; photos: number }[]; toCheck: number; sure: number;
};
export type SimilarPerson = PersonCard & { sim: number };
/** Opaque record returned by a merge; hand it back to undo it. */
export type MergeUndo = unknown;
export type FaceStats = { faces: number; people: number; bytes: number; auto: boolean; paused: boolean };
export const facesScan = () => invoke<number>('faces_scan');
export const peopleList = (includeSingles = false) => invoke<PeopleOverview>('people_list', { includeSingles });
/** `limit` faces from `offset` on, most typical first (limit 0: just the card and statistics). */
export const personGet = (id: number, offset = 0, limit = 0) => invoke<PersonDetail>('person_get', { id, offset, limit });
export const peopleSimilar = (id: number, limit = 3) => invoke<SimilarPerson[]>('people_similar', { id, limit });
export const personRename = (id: number, name: string) => invoke<void>('person_rename', { id, name });
export const personSetCover = (id: number, faceId: number) => invoke<void>('person_set_cover', { id, faceId });
export const personSetHidden = (id: number, hidden: boolean) => invoke<void>('person_set_hidden', { id, hidden });
export const peopleMerge = (ids: number[], into: number) => invoke<MergeUndo[]>('people_merge', { ids, into });
export const peopleUnmerge = (undo: MergeUndo[]) => invoke<void>('people_unmerge', { undo });
export const facesSplitOff = (faceIds: number[]) => invoke<number>('faces_split_off', { faceIds });
export const facesMove = (faceIds: number[], personId: number) => invoke<void>('faces_move', { faceIds, personId });
export const peopleRegroup = () => invoke<void>('people_regroup');
export const facesStats = () => invoke<FaceStats>('faces_stats');
export const facesSetOption = (key: 'auto' | 'paused', value: boolean) => invoke<void>('faces_set_option', { key, value });
export const facesDeleteAll = () => invoke<void>('faces_delete_all');
export const setTrashed = (ids: number[], trashed: boolean) => invoke<number>('set_trashed', { ids, trashed });
export const trashStats = (ids?: number[]) => invoke<TrashStats>('trash_stats', { ids: ids ?? null });
export const deletePermanently = (ids: number[]) => invoke<TrashStats>('delete_permanently', { ids });
/** Permanently deleted items that imports leave out, and the way to let them in again. */
export const removedCount = () => invoke<number>('removed_count');
export const removedAllow = () => invoke<number>('removed_allow');
export const listSources = () => invoke<SourceInfo[]>('list_sources');
export const dupOverview = (tier?: Tier, sort: 'size' | 'date' = 'size') => invoke<DupOverview>('dup_overview', { tier: tier ?? null, sort });
export const dupGroup = (id: number) => invoke<DupGroup>('dup_group', { id });
export const dupMerge = (groupId: number, primaryId: number) => invoke<{ groupId: number; copiesTrashed: number; bytesReclaimable: number }>('dup_merge', { groupId, primaryId });
export const dupDismiss = (groupId: number) => invoke<void>('dup_dismiss', { groupId });
export const dupMergeAllExact = () => invoke<number[]>('dup_merge_all_exact');
export const dupUndo = (groupIds: number[]) => invoke<number>('dup_undo', { groupIds });
export const dupScan = () => invoke<number>('dup_scan');
export const dupGetSensitivity = () => invoke<Sensitivity>('dup_get_sensitivity');
export const dupSetSensitivity = (level: Sensitivity) => invoke<void>('dup_set_sensitivity', { level });
export const tripsList = () => invoke<TripsOverview>('trips_list');
export const tripGet = (id: number) => invoke<TripDetail>('trip_get', { id });
export const tripsDetect = () => invoke<DetectSummary>('trips_detect');
export const tripsMarkReviewed = () => invoke<void>('trips_mark_reviewed');
export const tripRename = (id: number, name: string) => invoke<void>('trip_rename', { id, name });
export const tripSetCover = (id: number, assetId: number) => invoke<void>('trip_set_cover', { id, assetId });
export const tripSetLocked = (id: number, locked: boolean) => invoke<void>('trip_set_locked', { id, locked });
export const tripRemoveItems = (id: number, assetIds: number[]) => invoke<void>('trip_remove_items', { id, assetIds });
export const tripAddItems = (id: number, assetIds: number[]) => invoke<void>('trip_add_items', { id, assetIds });
export const tripsMerge = (ids: number[]) => invoke<number>('trips_merge', { ids });
export const tripSplit = (id: number, day: string) => invoke<number>('trip_split', { id, day });
export const tripDelete = (id: number) => invoke<void>('trip_delete', { id });
export const tripsGetSettings = () => invoke<TripSettings>('trips_get_settings');
export const tripsSetSettings = (settings: TripSettings) => invoke<DetectSummary>('trips_set_settings', { settings });
export const devicesList = () => invoke<DevicesView>('devices_list');
export const deviceRegister = (serial: string, name: string) => invoke<number>('device_register', { serial, name });
export const sourceSetOwner = (id: number, owner: string) => invoke<void>('source_set_owner', { id, owner });
export const deviceRename = (id: number, name: string) => invoke<void>('device_rename', { id, name });
export const deviceSetRoots = (id: number, roots: DeviceRoot[]) => invoke<void>('device_set_roots', { id, roots });
export const deviceSync = (id: number, full = false) => invoke<number>('device_sync', { id, full });
export const deviceSetSince = (id: number, since: number | null) => invoke<void>('device_set_since', { id, since });
export const deviceFetchWaDb = (id: number) => invoke<WaDbReport | null>('device_fetch_wa_db', { id });
export const waBackupPath = (id: number) => invoke<WaDbReport | null>('wa_backup_path', { id });
export const onDevicesChanged = (cb: () => void): Promise<UnlistenFn> => listen('devices-changed', () => cb());
export const takeoutStatus = () => invoke<TakeoutStatus>('takeout_status');
export const takeoutSetInbox = (path: string) => invoke<void>('takeout_set_inbox', { path });
export const takeoutSetAuto = (on: boolean) => invoke<void>('takeout_set_auto', { on });
export const takeoutImport = () => invoke<number>('takeout_import');
export const onTakeoutChanged = (cb: () => void): Promise<UnlistenFn> => listen('takeout-changed', () => cb());
export const chatsOverview = () => invoke<ChatsOverview>('chats_overview');
export const chatGet = (id: number) => invoke<ChatCard>('chat_get', { id });
export const chatCreate = (name: string, isGroup: boolean) => invoke<number>('chat_create', { name, isGroup });
export const chatSetAlias = (id: number, alias: string) => invoke<void>('chat_set_alias', { id, alias });
export const chatsAssign = (assetIds: number[], chatId: number) => invoke<number>('chats_assign', { assetIds, chatId });
export const chatsUnassign = (assetIds: number[]) => invoke<number>('chats_unassign', { assetIds });
export const chatsMerge = (ids: number[]) => invoke<number>('chats_merge', { ids });
export const chatSetHidden = (id: number, hidden: boolean) => invoke<void>('chat_set_hidden', { id, hidden });
export const chatDelete = (id: number) => invoke<void>('chat_delete', { id });
export type KeyCheck = { ok: boolean; problem: 'notInstalled' | 'locked' | 'notFound' | 'notAKey' | 'keychain' | 'noBackup' | 'wrongKey' | 'other' | null; message: string };
export type WaKeyState = { place: 'keychain' | 'onepassword' | 'memory' | null; reference: string | null; remember: boolean; stored: boolean };
export const waKeyGet = (sourceId: number | null) => invoke<WaKeyState>('wa_key_get', { sourceId });
export const waKeySet = (sourceId: number | null, reference: string, remember: boolean) => invoke<void>('wa_key_set', { sourceId, reference, remember });
export const waKeySave = (sourceId: number | null, key: string, keep: boolean) => invoke<WaKeyState>('wa_key_save', { sourceId, key, keep });
export const waKeyVerify = (sourceId: number) => invoke<KeyCheck>('wa_key_verify', { sourceId });
export const waKeyTry = (sourceId: number | null, k: { key?: string; reference?: string }) => invoke<KeyCheck>('wa_key_try', { sourceId, key: k.key ?? null, reference: k.reference ?? null });
export type PhoneTest = { roots: { label: string; path: string; files: number; missing: boolean }[]; read: boolean | null };
export const deviceTest = (id: number) => invoke<PhoneTest>('device_test', { id });
export type WaBackupFound = { name: string; modified: number; size: number; endToEnd: boolean };
export const deviceFindWaBackup = (id: number) => invoke<WaBackupFound | null>('device_find_wa_backup', { id });
export const onboardingGet = () => invoke<{ suggest: boolean }>('onboarding_get');
export const onboardingDone = () => invoke<void>('onboarding_done');
export const waKeyForget = (sourceId: number | null) => invoke<void>('wa_key_forget', { sourceId });
export const waKeyTest = (sourceId: number | null, reference: string) => invoke<KeyCheck>('wa_key_test', { sourceId, reference });
export const chatsResolveBackup = (sourceId: number | null, backupPath: string, contactsPath: string | null) => invoke<ResolveSummary>('chats_resolve_backup', { sourceId, backupPath, contactsPath });
export const chatsResolve = (sourceId: number, dbPath: string) => invoke<ResolveSummary>('chats_resolve', { sourceId, dbPath });
export type ToolStatus = { name: string; found: boolean; hint: string };
export type BackupInfo = { name: string; size: number; createdAt: number };
export type BuildInfo = { version: string; commit: string; dirty: boolean; branch: string; builtAt: string; profile: string };
export type SettingsOverview = { build: BuildInfo; version: string; libraryPath: string; dataDir: string; items: number; dbBytes: number; backups: BackupInfo[]; tools: ToolStatus[] };
export const settingsOverview = () => invoke<SettingsOverview>('settings_overview');
export type RestoreOptions = { items: number; backups: BackupInfo[]; canRebuild: boolean; unfinished: 'snapshot' | 'rebuild' | null; damaged: string | null };
export type RestoreSummary = { mode: 'snapshot' | 'rebuild'; added: number; relinked: number; dropped: number; missing: number; failed: number; errors: string[]; savedAs: string | null; peopleWaiting: number; cancelled: boolean };
export const restoreOptions = () => invoke<RestoreOptions>('restore_options');
/** With a backup's name: go back to it. Without: continue a stopped restore, or rebuild an empty library from its files. */
export const restoreStart = (name: string | null) => invoke<number>('restore_start', { name });
export const backupNow = () => invoke<BackupInfo>('backup_now');
export const setLibrary = (path: string) => invoke<void>('set_library', { path });
export const libraryInfo = () => invoke<{ path: string; items: number }>('library_info');
export const importFolder = (path: string) => invoke<number>('import_folder', { path });
export const cancelJob = (id: number) => invoke<boolean>('cancel_job', { id });
export const onJobProgress = (cb: (e: JobEvent) => void): Promise<UnlistenFn> => listen<JobEvent>('job-progress', (e) => cb(e.payload));

export async function pickDatabase(): Promise<string | null> {
  if (isWeb) return null; // folders and files live on the computer running the app
  const r = await open({ directory: false, multiple: false, title: 'Choose the WhatsApp backup', filters: [{ name: 'WhatsApp backup', extensions: ['crypt15', 'crypt14', 'crypt12', 'db'] }] });
  return typeof r === 'string' ? r : null;
}

export async function pickContacts(): Promise<string | null> {
  if (isWeb) return null; // folders and files live on the computer running the app
  const r = await open({ directory: false, multiple: false, title: 'Choose a contacts file', filters: [{ name: 'Contacts', extensions: ['vcf'] }] });
  return typeof r === 'string' ? r : null;
}

export async function pickFolder(title = 'Import photos from folder'): Promise<string | null> {
  if (isWeb) return null; // folders and files live on the computer running the app
  const r = await open({ directory: true, multiple: false, title });
  return typeof r === 'string' ? r : null;
}
export const mediaClassSet = (ids: number[], cls: string | null) => invoke<void>('media_class_set', { ids, class: cls });

export type WebStatus = { enabled: boolean; port: number; urls: string[]; qr: string | null; error: string | null };
export const webStatus = () => invoke<WebStatus>('web_status');
export const webSet = (enabled: boolean, port?: number) => invoke<WebStatus>('web_set', { enabled, port: port ?? null });
export type CleanupKind = { kind: 'screenshots' | 'memes' | 'animated' | 'black' | 'small'; count: number; bytes: number; sample: number[] };
export const cleanupOverview = () => invoke<CleanupKind[]>('cleanup_overview');
export type SearchChip = { kind: 'person' | 'place' | 'chat' | 'trip' | 'year' | 'month' | 'kind' | 'favorites' | 'text' | 'tag' | 'content'; label: string };
export type Interpretation = { filter: Filter; chips: SearchChip[] };
export const searchInterpret = (query: string) => invoke<Interpretation>('search_interpret', { query });
export type Memory = { year: number; count: number; sample: number[] };
export const onThisDay = () => invoke<Memory[]>('on_this_day');
export type Cluster = { lat: number; lon: number; count: number; place: string | null; sample: number; bbox: [number, number, number, number] };
export const mapClusters = (cell: number) => invoke<Cluster[]>('map_clusters', { cell });

/** Zip the chosen originals. On the computer: pick a folder and run as a background job. In a browser: the page downloads it. Resolves false if the user backed out. */
export async function exportItems(what: { ids?: number[]; filter?: Filter; name: string }): Promise<boolean> {
  if (isWeb) {
    const f = document.createElement('form');
    f.method = 'POST'; f.action = '/export'; f.style.display = 'none';
    const i = document.createElement('input');
    i.type = 'hidden'; i.name = 'payload'; i.value = JSON.stringify(what);
    f.append(i); document.body.append(f); f.submit(); f.remove();
    return true;
  }
  const folder = await pickFolder('Where should the zip go?');
  if (!folder) return false;
  await invoke<number>('export_zip', { ids: what.ids ?? null, filter: what.filter ?? null, name: what.name, folder });
  return true;
}
export const healthCheck = () => invoke<number>('health_check');
export const healthReport = () => invoke<HealthReport | null>('health_report');

export type Album = { id: number; name: string; items: number; coverId: number | null };
const mockAlbums: Album[] = [{ id: 1, name: 'Summer 2024', items: 42, coverId: 3 }, { id: 2, name: 'Best of the kids', items: 120, coverId: 9 }];
export const albumsList = () => (inTauri ? invoke<Album[]>('albums_list') : Promise.resolve(mockAlbums));
export const albumGet = (id: number) => (inTauri ? invoke<Album>('album_get', { id }) : Promise.resolve(mockAlbums.find((a) => a.id === id) ?? mockAlbums[0]));
export const albumCreate = (name: string, ids?: number[]) => invoke<number>('album_create', { name, ids: ids ?? null });
export const albumRename = (id: number, name: string) => invoke<void>('album_rename', { id, name });
export const albumDelete = (id: number) => invoke<void>('album_delete', { id });
export const albumAdd = (id: number, ids: number[]) => invoke<number>('album_add', { id, ids });
export const albumRemove = (id: number, ids: number[]) => invoke<number>('album_remove', { id, ids });
export const albumSetCover = (id: number, assetId: number) => invoke<void>('album_set_cover', { id, assetId });
export const tagsStatus = () => invoke<TagsStatus>('tags_status');
export const tagsSetAuto = (on: boolean) => invoke<void>('tags_set_auto', { on });
export const tagsInstall = () => invoke<number>('tags_install');
export const tagsScan = () => invoke<number>('tags_scan');

export type CalendarCandidate = { id: number; score: number; reasons: string[]; lowRes: boolean; width: number; height: number; takenAtUtc: number; similar: number[] };
export type CalendarSlot = { month: number; total: number; candidates: CalendarCandidate[] };
export type CalendarPlan = { slots: CalendarSlot[]; aesthetics: boolean };
export type CalendarOrientation = 'landscape' | 'portrait' | 'any';
export type CalendarExport = { folder: string; files: number; missingSlots: number[]; notJpeg: string[]; lowRes: string[] };
/** Slot 0 is the cover (best of the whole year), 1-12 the months. */
export const calendarCandidates = (sourceYear: number, targetYear: number, perSlot: number, orientation: CalendarOrientation) => invoke<CalendarPlan>('calendar_candidates', { sourceYear, targetYear, perSlot, orientation });
export type UpdateInfo = { version: string; current: string; notes: string | null };
export const updateCheck = () => invoke<UpdateInfo | null>('update_check');
export const updateInstall = () => invoke<void>('update_install');
export const updateRestart = () => invoke<void>('update_restart');
export const updateAutoGet = () => invoke<boolean>('update_auto_get');
export const updateAutoSet = (on: boolean) => invoke<void>('update_auto_set', { on });
export type Features = { calendar: boolean };
export const featuresGet = () => invoke<Features>('features_get');
export const featuresSet = (key: keyof Features, on: boolean) => invoke<Features>('features_set', { key, on });
export const calendarPicks = (year: number) => invoke<Record<string, number>>('calendar_picks', { year });
export const calendarSetPick = (year: number, slot: number, assetId: number | null) => invoke<Record<string, number>>('calendar_set_pick', { year, slot, assetId });
/** Desktop only: asks for a folder, then copies the picks there as 00_Titel, 01_Januar, ... Resolves null if the user backed out. */
export async function calendarExport(year: number): Promise<CalendarExport | null> {
  const folder = await pickFolder('Where should the calendar photos go?');
  return folder ? invoke<CalendarExport>('calendar_export', { year, folder }) : null;
}
