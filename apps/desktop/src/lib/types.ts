// Mirrors the Rust DTOs in src-tauri/src/commands.rs and vpn-core.

export type CoreState = "stopped" | "starting" | "running" | "stopping" | "failed";

export interface TrafficSnapshot {
  up_bps: number;
  down_bps: number;
  total_up: number;
  total_down: number;
  connected: boolean;
}

export interface SubscriptionUserInfo {
  upload?: number;
  download?: number;
  total?: number;
  expire?: number;
}

export interface SubscriptionView {
  id: string;
  name: string;
  enabled: boolean;
  url_hint: string | null;
  format: string | null;
  last_updated: number | null;
  userinfo: SubscriptionUserInfo | null;
  outbound_count: number;
  last_error: string | null;
  history: number[];
  has_url: boolean;
}

export interface OutboundView {
  tag: string;
  kind: string;
  label: string;
  endpoint: string;
  subscription_id: string | null;
  selected: boolean;
}

export type RuleKind = "process" | "domain" | "domain_suffix" | "ip_cidr" | "geo_ip";
// serde uses external tagging: unit variants are plain strings,
// `Outbound(tag)` becomes an object.
export type RuleTarget = "proxy" | "direct" | "block" | { outbound: string };

export interface RoutingRule {
  id: string;
  kind: RuleKind;
  value: string;
  enabled: boolean;
}

export interface RoutingGroup {
  id: string;
  name: string;
  enabled: boolean;
  target: RuleTarget;
  rules: RoutingRule[];
}

export type LogLevel = "info" | "debug" | "trace";

export interface SplitTunnel {
  enabled: boolean;
  vpn_only: string[];
  direct_only: string[];
}

export interface LogSettings {
  level: LogLevel;
  max_files: number;
  max_size_kb: number;
}

export interface DnsConfig {
  through_vpn: boolean;
  server: string;
  transport: "https" | "tls" | "udp" | null;
}

export interface RuleSetConfig {
  default_url: string;
  custom_url: string | null;
  update_interval_hours: number;
}

export interface ProxySettings {
  mixed_port: number;
  listen: string;
}

export interface AppSettings {
  schema_version: number;
  tun_enabled: boolean;
  proxy: ProxySettings;
  dns: DnsConfig;
  kill_switch: boolean;
  split_tunnel: SplitTunnel;
  log: LogSettings;
  subscription_refresh_hours: number;
  rule_set: RuleSetConfig;
  autostart: boolean;
  start_minimized: boolean;
  connect_on_start: boolean;
  selected_outbound: string | null;
}

export interface UiSnapshot {
  status: CoreState;
  status_label: string;
  status_detail: string | null;
  traffic: TrafficSnapshot;
  settings: AppSettings;
  subscriptions: SubscriptionView[];
  groups: RoutingGroup[];
  outbounds: OutboundView[];
  selected_outbound: string | null;
  config_path: string;
  data_dir: string;
  is_elevated: boolean;
  core_version: string | null;
  kill_switch_active: boolean;
  schema_version: number;
}

export interface LogEntry {
  ts_ms: number;
  level: "trace" | "debug" | "info" | "warn" | "error";
  source: "client" | "core";
  message: string;
}
