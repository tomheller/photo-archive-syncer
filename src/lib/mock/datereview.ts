// Fake "guessed date" items for the browser build; set/confirm behave like the Rust side (the item leaves the review).
import type { GuessedItem, GuessedOverview } from '#lib/api';
import { mockItem } from '#lib/mock/library';

const rows: [string, GuessedItem['source'], string, number][] = [
  ['Voluson004.jpg', 'mtime', 'Nops', 0], ['Voluson007.jpg', 'mtime', 'Nops', 1], ['kueche-02.png', 'mtime', 'Archive', 2],
  ['Voluson010.jpg', 'mtime', 'Nops', 3], ['VID_20190803_155247.mp4', 'video_meta', 'Eva poltern', 4],
  ['IMG-20161126-WA0000.jpg', 'filename', 'Photos from 2016', 5], ['IMG-20161126-WA0003.jpg', 'filename', 'Photos from 2016', 6],
  ['IMG-20170101-WA0005.jpg', 'filename', 'Photos from 2017', 7], ['IMG-20210404-WA0009.jpg', 'filename', 'Archive', 8],
  ['IMG-20220430-WA0010.jpg', 'filename', 'Archive', 9]
];
const T = (y: number, m: number, d: number, h = 12) => Date.UTC(y, m - 1, d, h) / 1000;
const when = [T(2026, 12, 5, 21), T(2026, 12, 5, 21), T(2026, 12, 5, 21), T(2026, 12, 5, 21), T(2019, 8, 3, 15), T(2016, 11, 26), T(2016, 11, 26), T(2017, 1, 1), T(2021, 4, 4), T(2022, 4, 30)];
let items: GuessedItem[] = rows.map(([name, source, folder, i]) => ({
  id: 900_000 + i, kind: name.endsWith('mp4') ? 'video' : 'photo', hasThumb: false, name, takenAtUtc: when[i], utcOffsetMin: 60, source, folder, bg: mockItem(300 + i * 7).bg
}));

export function mockGuessed(): GuessedOverview {
  return { items: structuredClone(items), mtime: items.filter((i) => i.source === 'mtime').length, filename: items.filter((i) => i.source === 'filename').length, videoMeta: items.filter((i) => i.source === 'video_meta').length };
}
export function mockDatesSet(ids: number[]) {
  const n = items.filter((i) => ids.includes(i.id)).length;
  items = items.filter((i) => !ids.includes(i.id));
  return n;
}
