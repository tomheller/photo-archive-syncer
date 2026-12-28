import type { BackupInfo, RestoreOptions, SettingsOverview, TagsStatus } from '#lib/api';
const now = () => Math.floor(Date.now() / 1000);
let backups: BackupInfo[] = [{ name: 'library-20261205-093012.db', size: 41_200_000, createdAt: now() - 86400 }, { name: 'library-20261204-091144.db', size: 40_900_000, createdAt: now() - 2 * 86400 }];
export async function mockSettings(): Promise<SettingsOverview> {
  return { build: { version: '0.1.0', commit: 'a1b2c3d4', dirty: false, branch: 'main', builtAt: new Date().toISOString().slice(0, 19) + 'Z', profile: 'debug' }, version: '0.1.0', libraryPath: '/home/you/Pictures/PhotoArchive', dataDir: '/home/you/.local/share/dev.tom.photoarchivesyncer', items: 48213, dbBytes: 41_500_000, backups: structuredClone(backups),
    tools: [{ name: 'adb', found: true, hint: '' }, { name: 'ffmpeg', found: true, hint: '' }, { name: 'op', found: true, hint: '' }, { name: 'rclone', found: false, hint: 'Only to fetch Google Takeout zips from Google Drive.' }] };
}
/** `?restore=rebuild|unfinished|damaged` in the address shows the other states. */
export function mockRestoreOptions(): RestoreOptions {
  const q = new URLSearchParams(location.search).get('restore');
  return { items: q ? 0 : 48213, backups: q === 'rebuild' ? [] : structuredClone(backups), canRebuild: q === 'rebuild' || q === 'damaged', unfinished: q === 'unfinished' ? 'rebuild' : null, damaged: q === 'damaged' ? 'library-damaged-20261227-091500.db' : null };
}
export async function mockBackup(): Promise<BackupInfo> { const b = { name: `library-${new Date().toISOString().replace(/\D/g, '').slice(0, 8)}-${new Date().toTimeString().slice(0, 8).replace(/:/g, '')}.db`, size: 41_500_000, createdAt: now() }; backups = [b, ...backups].slice(0, 7); return b; }
/** `?tags=installed` in the address shows the installed state. */
export const mockTags = (): TagsStatus => ({ installed: new URLSearchParams(location.search).get('tags') === 'installed', embedded: 1200, total: 48213, dir: '', auto: true });
