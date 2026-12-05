// Thin wrapper over the Rust commands. In a plain browser (npm run dev) there is no backend: callers fall back to mock data.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export type Granularity = 'year' | 'month' | 'day';
export type Filter = {
  favoritesOnly?: boolean; kind?: 'photo' | 'video'; hasLocation?: boolean;
  trashed?: boolean; hideWhatsapp?: boolean; sourceId?: number;
};
export type SourceInfo = { id: number; kind: string; name: string; items: number };
export type TrashStats = { count: number; bytes: number };
export type Section = { key: string; photos: number; videos: number; offsetIndex: number };
export type Item = {
  id: number; kind: 'photo' | 'video'; favorite: boolean; hasThumb: boolean;
  width: number | null; height: number | null; durationMs: number | null; takenAtUtc: number; utcOffsetMin: number;
  /** Browser-only placeholder fill (mock data). */
  bg?: string;
};
export type Detail = {
  id: number; kind: 'photo' | 'video'; path: string; sizeBytes: number; width: number | null; height: number | null;
  durationMs: number | null; takenAtUtc: number; utcOffsetMin: number; takenAtSource: string;
  lat: number | null; lon: number | null; cameraMake: string | null; cameraModel: string | null; favorite: boolean;
  occurrences: { sourceKind: string; sourceName: string; sourcePath: string }[];
};
export type Summary = {
  discovered: number; skippedUnchanged: number; newAssets: number; alreadyInLibrary: number;
  thumbFailures: number; failed: number; errors: string[]; cancelled: boolean;
};
export type JobEvent = {
  id: number; kind: string; state: 'running' | 'done' | 'failed' | 'cancelled';
  done: number; total: number; summary: Summary | null; error: string | null;
};

export const mediaUrl = (id: number) => `media://localhost/${id}`;
export const thumbUrl = (id: number, size: 256 | 1024 = 256) => `thumb://localhost/${size}/${id}`;

export const getSections = (granularity: Granularity, filter: Filter = {}) =>
  invoke<Section[]>('get_sections', { granularity, filter });
export const getItems = (offset: number, limit: number, filter: Filter = {}) =>
  invoke<Item[]>('get_items', { offset, limit, filter });
export const getDetail = (id: number) => invoke<Detail>('get_item_detail', { id });
export const setFavorite = (ids: number[], favorite: boolean) => invoke<number>('set_favorite', { ids, favorite });
export const setTrashed = (ids: number[], trashed: boolean) => invoke<number>('set_trashed', { ids, trashed });
export const trashStats = (ids?: number[]) => invoke<TrashStats>('trash_stats', { ids: ids ?? null });
export const deletePermanently = (ids: number[]) => invoke<TrashStats>('delete_permanently', { ids });
export const listSources = () => invoke<SourceInfo[]>('list_sources');
export const libraryInfo = () => invoke<{ path: string; items: number }>('library_info');
export const importFolder = (path: string) => invoke<number>('import_folder', { path });
export const cancelJob = (id: number) => invoke<boolean>('cancel_job', { id });
export const onJobProgress = (cb: (e: JobEvent) => void): Promise<UnlistenFn> => listen<JobEvent>('job-progress', (e) => cb(e.payload));

export async function pickFolder(): Promise<string | null> {
  const r = await open({ directory: true, multiple: false, title: 'Import photos from folder' });
  return typeof r === 'string' ? r : null;
}
