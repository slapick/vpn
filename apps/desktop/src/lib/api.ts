import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  LogEntry,
  RoutingGroup,
  UiSnapshot,
} from "./types";

export const getSnapshot = () => invoke<UiSnapshot>("app_snapshot");

export const addSubscription = (name: string, url: string) =>
  invoke<UiSnapshot>("add_subscription", { name, url });

export const updateSubscription = (id: string, name: string | null, url: string | null) =>
  invoke<UiSnapshot>("update_subscription", { id, name, url });

export const removeSubscription = (id: string) =>
  invoke<UiSnapshot>("remove_subscription", { id });

export const setSubscriptionEnabled = (id: string, enabled: boolean) =>
  invoke<UiSnapshot>("set_subscription_enabled", { id, enabled });

export const refreshSubscription = (id: string) =>
  invoke<UiSnapshot>("refresh_subscription", { id });

export const refreshAllSubscriptions = () =>
  invoke<UiSnapshot>("refresh_all_subscriptions");

export const saveSettings = (settings: AppSettings) =>
  invoke<UiSnapshot>("save_settings", { settings });

export const saveGroups = (groups: RoutingGroup[]) =>
  invoke<UiSnapshot>("save_groups", { groups });

export const selectOutbound = (tag: string) =>
  invoke<UiSnapshot>("select_outbound", { tag });

export const startCore = () => invoke<UiSnapshot>("start_core");
export const stopCore = () => invoke<UiSnapshot>("stop_core");
export const toggleCore = () => invoke<UiSnapshot>("toggle_core");
export const dryRun = () => invoke<string>("dry_run");

export const getLogs = (limit = 400) => invoke<LogEntry[]>("get_logs", { limit });
export const clearLogs = () => invoke<void>("clear_logs");
export const openDataDir = () => invoke<void>("open_data_dir");
export const requestElevation = () => invoke<boolean>("request_elevation");
