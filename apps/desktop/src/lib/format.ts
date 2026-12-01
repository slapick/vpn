export function formatBytes(bytes: number | null | undefined, digits = 1): string {
  if (bytes === null || bytes === undefined || Number.isNaN(bytes)) return "—";
  if (bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  const exponent = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / 1024 ** exponent;
  return `${value.toFixed(value >= 100 || exponent === 0 ? 0 : digits)} ${units[exponent]}`;
}

export function formatSpeed(bytesPerSecond: number): string {
  return `${formatBytes(bytesPerSecond)}/s`;
}

export function formatDate(unixSeconds: number | null | undefined): string {
  if (!unixSeconds) return "—";
  const date = new Date(unixSeconds * 1000);
  return date.toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function formatDay(unixSeconds: number | null | undefined): string {
  if (!unixSeconds) return "—";
  return new Date(unixSeconds * 1000).toLocaleDateString("ru-RU", {
    day: "2-digit",
    month: "long",
    year: "numeric",
  });
}

export function daysLeft(unixSeconds: number | null | undefined): number | null {
  if (!unixSeconds) return null;
  const diff = unixSeconds * 1000 - Date.now();
  return Math.ceil(diff / 86_400_000);
}

export function relativeTime(unixSeconds: number | null | undefined): string {
  if (!unixSeconds) return "никогда";
  const diffSeconds = Math.round(Date.now() / 1000 - unixSeconds);
  const absolute = Math.abs(diffSeconds);
  const formatter = new Intl.RelativeTimeFormat("ru", { numeric: "auto" });
  if (absolute < 60) return formatter.format(-diffSeconds, "second");
  if (absolute < 3600) return formatter.format(-Math.round(diffSeconds / 60), "minute");
  if (absolute < 86_400) return formatter.format(-Math.round(diffSeconds / 3600), "hour");
  return formatter.format(-Math.round(diffSeconds / 86_400), "day");
}

export function targetLabel(target: import("./types").RuleTarget): string {
  if (typeof target === "string") {
    if (target === "proxy") return "VPN";
    if (target === "direct") return "Direct";
    return "Block";
  }
  return target.outbound;
}

export function ruleKindLabel(kind: string): string {
  switch (kind) {
    case "process":
      return "процесс";
    case "domain":
      return "домен";
    case "domain_suffix":
      return "суффикс";
    case "ip_cidr":
      return "IP";
    case "geo_ip":
      return "geoip";
    default:
      return kind;
  }
}
