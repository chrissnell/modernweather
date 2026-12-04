/** Short-lived confirmations ("Saved."), shown bottom-right by <Toaster />. */
export type ToastTone = 'success' | 'danger' | 'info' | 'warning' | 'neutral';

interface Toast {
  id: number;
  message: string;
  tone: ToastTone;
}

class Toasts {
  items = $state<Toast[]>([]);
  #next = 1;

  push(message: string, tone: ToastTone = 'neutral'): void {
    const id = this.#next++;
    this.items = [...this.items, { id, message, tone }];
    setTimeout(() => this.dismiss(id), tone === 'danger' ? 8000 : 4000);
  }

  dismiss(id: number): void {
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new Toasts();

/** Same call shape the pages already use. */
export function toast(message: string, tone: ToastTone = 'neutral'): void {
  toasts.push(message, tone);
}
