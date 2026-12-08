import { describe, expect, it } from 'vitest';
import { dateRange, tripDayLabel } from './format';

const u = (s: string) => Date.parse(s + 'T12:00:00Z') / 1000;

describe('dateRange', () => {
  it('collapses what the two ends share', () => {
    expect(dateRange(u('2024-03-04'), u('2024-03-09'))).toBe('4–9 Mar 2024');
    expect(dateRange(u('2024-03-04'), u('2024-03-04'))).toBe('4 Mar 2024');
    expect(dateRange(u('2024-02-28'), u('2024-03-03'))).toBe('28 Feb – 3 Mar 2024');
    expect(dateRange(u('2023-12-28'), u('2024-01-03'))).toBe('28 Dec 2023 – 3 Jan 2024');
  });
  it('reads the local day from the recorded offset', () => {
    expect(dateRange(Date.parse('2024-03-04T23:30:00Z') / 1000, Date.parse('2024-03-04T23:30:00Z') / 1000, 120)).toBe('5 Mar 2024');
  });
});

describe('tripDayLabel', () => {
  it('numbers days from the first one and adds the place', () => {
    expect(tripDayLabel('2024-03-04', '2024-03-04', 'Lisbon')).toBe('Day 1 · Mon 4 Mar · Lisbon');
    expect(tripDayLabel('2024-03-06', '2024-03-04')).toBe('Day 3 · Wed 6 Mar');
    expect(tripDayLabel('undated', '2024-03-04')).toBe('undated');
    expect(tripDayLabel('', '2024-03-04')).toBe('No date');
    expect(tripDayLabel('2024-03-04', '')).toBe('Day 1 · Mon 4 Mar');
    expect(tripDayLabel('2024-03-01', '2024-02-28', 'X')).toBe('Day 3 · Fri 1 Mar · X'); // leap day in between
  });
});
