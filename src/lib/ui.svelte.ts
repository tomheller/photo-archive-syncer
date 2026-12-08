export type Theme = 'dark' | 'light';
export type Zoom = 'year' | 'month' | 'day';

function initialTheme(): Theme {
  if (typeof localStorage !== 'undefined') {
    const saved = localStorage.getItem('pas.theme');
    if (saved === 'dark' || saved === 'light') return saved;
  }
  if (typeof matchMedia !== 'undefined' && matchMedia('(prefers-color-scheme: light)').matches) return 'light';
  return 'dark';
}

class UiState {
  theme = $state<Theme>(initialTheme());
  sidebarCollapsed = $state(false);
  /** A narrow screen (phone): the layout changes in phone.css, and a few behaviours here (tile counts, gutters). */
  phone = $state(typeof matchMedia !== 'undefined' && matchMedia('(max-width: 760px)').matches);
  zoom = $state<Zoom>('month');
  tileSize = $state(3);
  /** Timeline filters (Favorites/Trash views layer their own on top). */
  filter = $state<{ kind?: 'photo' | 'video'; favoritesOnly: boolean; hasLocation: boolean; hideWhatsapp: boolean; hideGraphics?: boolean; sourceId?: number; direction?: 'sent' | 'received'; phoneId?: number; personId?: number }>({
    favoritesOnly: false, hasLocation: false, hideWhatsapp: false
  });
  selectMode = $state(false);

  get activeFilters() {
    const f = this.filter;
    return (f.kind ? 1 : 0) + +f.favoritesOnly + +f.hasLocation + +f.hideWhatsapp + +!!f.hideGraphics + (f.sourceId !== undefined ? 1 : 0) + (f.direction ? 1 : 0) + (f.phoneId !== undefined ? 1 : 0) + (f.personId !== undefined ? 1 : 0);
  }
  resetFilters() {
    this.filter = { favoritesOnly: false, hasLocation: false, hideWhatsapp: false };
  }

  toggleTheme() {
    this.theme = this.theme === 'dark' ? 'light' : 'dark';
    localStorage.setItem('pas.theme', this.theme);
  }
}

export const ui = new UiState();
