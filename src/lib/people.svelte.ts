// People found by the face scan, for the People pages.
import * as api from '#lib/api';
import * as mock from '#lib/mock/people';
import type { PeopleOverview, PersonDetail, SimilarPerson, MergeUndo, FaceStats } from '#lib/api';

const { inTauri } = api;
const RECENT = 'pas.recentPeople';

class People {
  overview = $state.raw<PeopleOverview | null>(null);
  showSingles = $state(false);
  /** Last people used in the Library filter, newest first. */
  recent = $state<number[]>(JSON.parse((typeof localStorage !== 'undefined' && localStorage.getItem(RECENT)) || '[]'));

  async load() {
    this.overview = inTauri ? await api.peopleList(this.showSingles) : mock.mockPeople(this.showSingles);
  }
  /** One person with `limit` faces from `offset` (default none: the card and statistics only). */
  get = (id: number, offset = 0, limit = 0): Promise<PersonDetail> => (inTauri ? api.personGet(id, offset, limit) : Promise.resolve(mock.mockPerson(id, offset, limit)));
  similar = (id: number): Promise<SimilarPerson[]> => (inTauri ? api.peopleSimilar(id, 3) : Promise.resolve(mock.mockSimilar(id)));
  async scan() {
    if (inTauri) await api.facesScan();
    else { mock.mockScan(); await this.load(); }
  }
  async rename(id: number, name: string) { if (inTauri) await api.personRename(id, name); else mock.mockRename(id, name); }
  async setCover(id: number, faceId: number) { if (inTauri) await api.personSetCover(id, faceId); else mock.mockCover(id, faceId); }
  async hide(id: number, hidden: boolean) { if (inTauri) await api.personSetHidden(id, hidden); else mock.mockHide(id, hidden); }
  async merge(ids: number[], into: number): Promise<MergeUndo[]> { return inTauri ? api.peopleMerge(ids, into) : mock.mockMerge(ids, into); }
  async unmerge(undo: MergeUndo[]) { if (inTauri) await api.peopleUnmerge(undo); else mock.mockUnmerge(undo as never); }
  async splitOff(faceIds: number[]) { return inTauri ? api.facesSplitOff(faceIds) : mock.mockSplit(faceIds); }
  async move(faceIds: number[], personId: number) { if (inTauri) await api.facesMove(faceIds, personId); else mock.mockMove(faceIds, personId); }
  async regroup() { if (inTauri) await api.peopleRegroup(); }
  stats = (): Promise<FaceStats> => (inTauri ? api.facesStats() : Promise.resolve(mock.mockStats()));
  async setOption(key: 'auto' | 'paused', value: boolean) { if (inTauri) await api.facesSetOption(key, value); else mock.mockOption(key, value); }
  async deleteAll() { if (inTauri) await api.facesDeleteAll(); else mock.mockDeleteAll(); await this.load(); }
  remember(id: number) {
    this.recent = [id, ...this.recent.filter((r) => r !== id)].slice(0, 5);
    localStorage.setItem(RECENT, JSON.stringify(this.recent));
  }
}

export const people = new People();
