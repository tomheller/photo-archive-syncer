// People found by the face scan, for the People pages.
import { inTauri, facesScan, peopleList, personGet, personSetCover, personRename, personSetHidden, peopleMerge, facesSplitOff, peopleRegroup, type PeopleOverview, type PersonDetail } from '#lib/api';
import * as mock from '#lib/mock/people';

class People {
  overview = $state.raw<PeopleOverview | null>(null);
  showSingles = $state(false);

  async load() {
    this.overview = inTauri ? await peopleList(this.showSingles) : mock.mockPeople(this.showSingles);
  }
  /** The person with their `limit` clearest faces (default none: the name and counts only). */
  get = (id: number, limit = 0): Promise<PersonDetail> => (inTauri ? personGet(id, limit) : Promise.resolve(mock.mockPerson(id, limit)));
  async setCover(id: number, faceId: number) { if (inTauri) await personSetCover(id, faceId); else mock.mockCover(id, faceId); }
  async scan() {
    if (inTauri) await facesScan();
    else { mock.mockScan(); await this.load(); }
  }
  async rename(id: number, name: string) { if (inTauri) await personRename(id, name); else mock.mockRename(id, name); }
  async hide(id: number, hidden: boolean) { if (inTauri) await personSetHidden(id, hidden); else mock.mockHide(id, hidden); }
  async merge(ids: number[], into: number) { if (inTauri) await peopleMerge(ids, into); else mock.mockMerge(ids, into); }
  async splitOff(faceIds: number[]) { return inTauri ? facesSplitOff(faceIds) : mock.mockSplit(faceIds); }
  async regroup() { if (inTauri) await peopleRegroup(); }
}

export const people = new People();
