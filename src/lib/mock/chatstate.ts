// Mock WhatsApp state shared by the mock gallery (badge, filters) and the mock chat operations. Items are mock indexes.
const hash = (i: number) => { let h = (i + 1) * 2246822519 >>> 0; h ^= h >>> 15; h = Math.imul(h, 2654435761) >>> 0; return (h ^ (h >>> 13)) >>> 0; };

export type MockChat = { id: number; name: string; alias: string | null; isGroup: boolean; phones: string[] };
const chats = new Map<number, MockChat>();
const NAMES: [string, boolean][] = [['Family', true], ['Maya', false], ['Hiking Tirol', true], ['+41 79 555 00 11', false], ['Papa', false], ['Book club', true], ['Anna & Leo', false], ['Flatmates', true]];
NAMES.forEach(([name, isGroup], k) => chats.set(k + 1, { id: k + 1, name, alias: null, isGroup, phones: k % 3 === 0 ? ["Alex's Pixel 8", "Alex's Galaxy"] : [k % 2 ? "Alex's Pixel 8" : "Alex's Galaxy"] }));

/** Chat for items the user moved by hand: undefined = never touched, null = back to Unsorted. */
const overrides = new Map<number, number | null>();
let nextId = NAMES.length + 1;

export const chatState = {
  version: 0,
  chats: () => [...chats.values()],
  get: (id: number) => chats.get(id),
  /** About one item in nine came from WhatsApp. */
  isWa: (i: number) => hash(i) % 9 === 0,
  /** The phone (mock source id 1 = Alex's, 2 = Nora's) a WhatsApp item came from. */
  phoneOf(i: number): number | null { return this.isWa(i) ? 1 + (hash(i + 31) % 2) : null; },
  /** Roughly a third of WhatsApp items were sent by the phone's owner. */
  directionOf(i: number): 'sent' | 'received' | null { return this.isWa(i) ? (hash(i + 7919) % 3 === 0 ? 'sent' : 'received') : null; },
  owners: { 1: 'Alex', 2: 'Nora' } as Record<number, string>,
  /** What the grid shows: who sent or received the item. A photo Alex sent is often "received" on Nora's phone too. */
  waDirs(i: number): { direction: 'sent' | 'received'; owner: string | null }[] {
    const p = this.phoneOf(i), d = this.directionOf(i);
    if (p === null || d === null) return [];
    const out: { direction: 'sent' | 'received'; owner: string | null }[] = [{ direction: d, owner: this.owners[p] }];
    if (hash(i + 5) % 7 === 0) out.push({ direction: d === 'sent' ? 'received' : 'sent', owner: this.owners[3 - p] });
    return out;
  },
  chatOf(i: number): number | null {
    if (!this.isWa(i)) return null;
    const o = overrides.get(i);
    if (o !== undefined) return o !== null && chats.has(o) ? o : null;
    const h = hash(i >> 2);
    return h % 4 === 0 ? null : ((h >>> 5) % NAMES.length) + 1; // a quarter has no chat yet
  },
  create(name: string, isGroup: boolean) { const id = nextId++; chats.set(id, { id, name, alias: null, isGroup, phones: [] }); this.version++; return id; },
  assign(ids: number[], chat: number | null) { for (const i of ids) if (this.isWa(i)) overrides.set(i, chat); this.version++; },
  delete(id: number) { chats.delete(id); this.version++; },
  bump() { this.version++; }
};
