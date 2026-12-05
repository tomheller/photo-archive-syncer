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
  zoom = $state<Zoom>('month');
  tileSize = $state(3);
  showWhatsApp = $state(true);

  toggleTheme() {
    this.theme = this.theme === 'dark' ? 'light' : 'dark';
    localStorage.setItem('pas.theme', this.theme);
  }
}

export const ui = new UiState();
