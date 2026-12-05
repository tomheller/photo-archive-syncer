export type Toast = { id: number; message: string; actionLabel?: string; action?: () => void };

class Toasts {
  list = $state<Toast[]>([]);
  private seq = 0;

  show(message: string, opts: { actionLabel?: string; action?: () => void; ms?: number } = {}) {
    const id = ++this.seq;
    this.list = [...this.list.slice(-2), { id, message, actionLabel: opts.actionLabel, action: opts.action }];
    // Undo toasts stay a little longer than plain confirmations.
    setTimeout(() => this.dismiss(id), opts.ms ?? (opts.action ? 8000 : 4000));
  }
  dismiss(id: number) {
    this.list = this.list.filter((t) => t.id !== id);
  }
  act(t: Toast) {
    t.action?.();
    this.dismiss(t.id);
  }
}

export const toasts = new Toasts();
