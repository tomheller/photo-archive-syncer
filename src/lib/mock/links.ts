// Shared between the mock gallery and the mock duplicate groups, so stacking in the timeline matches the Duplicates page.
export type MockStack = { gid: number; members: number[]; primary: number; open: boolean }; // members are item indexes
export const stacks: MockStack[] = [];
export const links = { version: 0 };
export const touch = () => links.version++;
