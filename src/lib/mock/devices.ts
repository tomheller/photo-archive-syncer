// Browser-only phones, so the Devices page can be built and judged without a cable.
import type { PhoneTest, WaBackupFound, DeviceInfo, DevicesView, DeviceRoot } from '#lib/api';

const wa: DeviceRoot[] = [
  { id: 'whatsapp', label: 'WhatsApp', path: '/sdcard/Android/media/com.whatsapp/WhatsApp/Media', enabled: true },
  { id: 'whatsapp-legacy', label: 'WhatsApp (older location)', path: '/sdcard/WhatsApp/Media', enabled: true }
];
const now = () => Math.floor(Date.now() / 1000);

const phones: DeviceInfo[] = [
  { since: null, suggestedSince: now() - 86400 * 20, sourceId: 1, serial: 'PX8', model: 'Pixel 8', name: "Alex's Pixel 8", owner: 'Alex', state: 'ready', registered: true, lastSyncAt: now() - 7200, items: 5310, roots: [...wa, { id: 'camera', label: 'Camera', path: '/sdcard/DCIM', enabled: false }] },
  { since: null, suggestedSince: now() - 86400 * 20, sourceId: 2, serial: 'GX', model: 'SM S918B', name: "Alex's Galaxy", owner: 'Nora', state: 'ready', registered: true, lastSyncAt: now() - 86400 * 9, items: 21840,
    roots: [...wa, { id: 'camera', label: 'Camera', path: '/sdcard/DCIM', enabled: true }, { id: 'sd-dcim:ABCD-1234', label: 'SD card · DCIM', path: '/storage/ABCD-1234/DCIM', enabled: true }, { id: 'sd-pictures:ABCD-1234', label: 'SD card · Pictures', path: '/storage/ABCD-1234/Pictures', enabled: true }] }
];

export async function mockDevices(): Promise<DevicesView> {
  return { adb: '/usr/bin/adb', devices: structuredClone(phones) };
}
export async function mockRegister(serial: string, name: string) { void serial; void name; return 3; }
export async function mockRename(id: number, name: string) { const p = phones.find((d) => d.sourceId === id); if (p) p.name = name.trim(); }
export async function mockSetOwner(id: number, owner: string) { const p = phones.find((d) => d.sourceId === id); if (p) p.owner = owner.trim() || null; }
export async function mockSetRoots(id: number, roots: DeviceRoot[]) { const p = phones.find((d) => d.sourceId === id); if (p) p.roots = structuredClone(roots); }
export async function mockSetSince(id: number, since: number | null) { const p = phones.find((d) => d.sourceId === id); if (p) p.since = since; }
export function mockFinishSync(id: number) { const p = phones.find((d) => d.sourceId === id); if (p) { p.lastSyncAt = now(); p.items += 42; } }
export async function mockDeviceTest(id: number): Promise<PhoneTest> {
  await new Promise((r) => setTimeout(r, 600));
  return { roots: (phones.find((d) => d.sourceId === id)?.roots ?? []).filter((r) => r.enabled).map((r, i) => ({ label: r.label, path: r.path, files: i === 1 ? 0 : 2310, missing: i === 1 })), read: true };
}
export async function mockFindBackup(id: number): Promise<WaBackupFound | null> {
  await new Promise((r) => setTimeout(r, 400));
  return { name: id === 1 ? 'msgstore.db.crypt15' : 'msgstore.db.crypt14', modified: now() - 3600 * 5, size: 91e6, endToEnd: id === 1 };
}
