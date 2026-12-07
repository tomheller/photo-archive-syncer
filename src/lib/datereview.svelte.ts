// Items whose date was guessed, for the review page and the sidebar badge.
import { inTauri, datesGuessed, datesSet, type GuessedOverview } from '#lib/api';
import { mockGuessed, mockDatesSet } from '#lib/mock/datereview';

class DateReview {
  overview = $state.raw<GuessedOverview | null>(null);
  get total() {
    return this.overview?.items.length ?? 0;
  }
  async load() {
    this.overview = inTauri ? await datesGuessed() : mockGuessed();
  }
  /** Give `ids` a new date (`YYYY-MM-DDTHH:MM`), or with no date say the current one is right. Either way they leave the review. */
  async set(ids: number[], local?: string) {
    const n = inTauri ? await datesSet(ids, local) : mockDatesSet(ids);
    await this.load();
    return n;
  }
}

export const dateReview = new DateReview();
