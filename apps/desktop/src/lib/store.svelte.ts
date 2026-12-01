import * as api from "./api";
import type { AppSettings, RoutingGroup, UiSnapshot } from "./types";

export interface Toast {
  id: number;
  text: string;
  kind: "info" | "success" | "error";
}

const POLL_INTERVAL_MS = 1500;
const THEME_KEY = "slapvpn.theme";

class AppStore {
  snapshot = $state<UiSnapshot | null>(null);
  loading = $state(true);
  busy = $state(false);
  error = $state<string | null>(null);
  toasts = $state<Toast[]>([]);
  theme = $state<"dark" | "light">("dark");

  private timer: ReturnType<typeof setInterval> | null = null;
  private inFlight = false;
  private toastSeq = 0;

  async init(): Promise<void> {
    this.restoreTheme();
    await this.refresh();
    this.startPolling();
  }

  startPolling(): void {
    if (this.timer !== null) return;
    this.timer = setInterval(() => {
      void this.refresh();
    }, POLL_INTERVAL_MS);
  }

  stopPolling(): void {
    if (this.timer !== null) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  async refresh(): Promise<void> {
    if (this.inFlight) return;
    this.inFlight = true;
    try {
      this.snapshot = await api.getSnapshot();
      this.error = null;
    } catch (error) {
      this.error = String(error);
    } finally {
      this.inFlight = false;
      this.loading = false;
    }
  }

  /** Runs an API call, shows a toast and applies the returned snapshot. */
  async run<T>(
    action: () => Promise<T>,
    options: { success?: string; snapshot?: boolean } = {},
  ): Promise<T | null> {
    this.busy = true;
    try {
      const result = await action();
      if (options.snapshot && isSnapshot(result)) {
        this.snapshot = result;
      } else {
        await this.refresh();
      }
      if (options.success) this.notify(options.success, "success");
      return result;
    } catch (error) {
      this.notify(String(error), "error");
      return null;
    } finally {
      this.busy = false;
    }
  }

  async toggleCore(): Promise<void> {
    const connected = this.snapshot?.status === "running" || this.snapshot?.status === "starting";
    await this.run(api.toggleCore, {
      snapshot: true,
      success: connected ? "Отключено" : "Подключено",
    });
  }

  async saveSettings(settings: AppSettings, success = "Настройки сохранены"): Promise<void> {
    await this.run(() => api.saveSettings(settings), { snapshot: true, success });
  }

  async saveGroups(groups: RoutingGroup[], success = "Маршрутизация сохранена"): Promise<void> {
    await this.run(() => api.saveGroups(groups), { snapshot: true, success });
  }

  notify(text: string, kind: Toast["kind"] = "info"): void {
    const id = ++this.toastSeq;
    this.toasts = [...this.toasts, { id, text, kind }];
    setTimeout(() => {
      this.toasts = this.toasts.filter((toast) => toast.id !== id);
    }, 5000);
  }

  dismissToast(id: number): void {
    this.toasts = this.toasts.filter((toast) => toast.id !== id);
  }

  toggleTheme(): void {
    this.theme = this.theme === "dark" ? "light" : "dark";
    this.applyTheme();
  }

  private restoreTheme(): void {
    const saved = localStorage.getItem(THEME_KEY);
    if (saved === "dark" || saved === "light") this.theme = saved;
    this.applyTheme();
  }

  private applyTheme(): void {
    document.documentElement.dataset.theme = this.theme;
    localStorage.setItem(THEME_KEY, this.theme);
  }
}

function isSnapshot(value: unknown): value is UiSnapshot {
  return typeof value === "object" && value !== null && "status" in value && "settings" in value;
}

export const store = new AppStore();
