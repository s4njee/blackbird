import type { SettingKey, SettingValue } from "../../lib/live/protocol";

export type SettingInput = string | boolean;
export type Validated = { value: SettingValue } | { error: string };

function validSchedule(value: string): boolean {
  const [days, times, ...extra] = value.toLowerCase().split(/\s+/);
  if (!days || !times || extra.length) return false;
  const day = "(?:mon|tue|wed|thu|fri|sat|sun)";
  const part = new RegExp(`^(?:daily|every|${day}(?:-${day})?)$`);
  if (!days.split(",").every((piece) => part.test(piece))) return false;
  const time = /^(\d{1,2}):([0-5]\d)-(\d{1,2}):([0-5]\d)$/.exec(times);
  if (!time) return false;
  const start = Number(time[1]) * 60 + Number(time[2]);
  const end = Number(time[3]) * 60 + Number(time[4]);
  return start < 1440 && end < 1440 && start !== end;
}

export function validateSetting(key: SettingKey, input: SettingInput): Validated {
  if (key.kind === "boolean") return typeof input === "boolean" ? { value: input } : { error: "Choose on or off." };
  if (typeof input !== "string") return { error: "Enter a value." };
  const value = input.trim();
  if (key.kind === "integer") {
    const number = Number(value);
    if (!/^[+-]?\d+$/.test(value) || !Number.isSafeInteger(number) || number < key.min || number > key.max) {
      return { error: `Enter a whole number from ${key.min} to ${key.max}.` };
    }
    return { value: number };
  }
  if (key.kind === "choice") {
    return key.options?.some((option) => option.value === value) ? { value } : { error: "Choose a value." };
  }
  if (["\0", "\r", "\n"].some((character) => input.includes(character)) || new TextEncoder().encode(value).length > 4096) {
    return { error: "Enter a single line of at most 4,096 bytes." };
  }
  if (key.id === "network.port_range") {
    const ports = /^(\d+)(?:\s*-\s*(\d+))?$/.exec(value);
    if (!ports || Number(ports[1]) < 1 || Number(ports[2] ?? ports[1]) > 65535 ||
      Number(ports[1]) > Number(ports[2] ?? ports[1])) {
      return { error: "Enter a port from 1 to 65535 or a range such as 6881-6889." };
    }
  }
  if (key.path && !(key.id === "rstorrent.incomplete_dir" && value === "") && (!value.startsWith("/") || /\/\.{1,2}(\/|$)|\/\//.test(value))) {
    return { error: "Enter a clean absolute path." };
  }
  if (key.id === "rstorrent.move_completed" && value) {
    if (value.split("{label}").length > 2) return { error: "Use {label} at most once." };
    const path = value.replaceAll("{label}", "label");
    if (!path.startsWith("/") || /\/\.{1,2}(\/|$)|\/\/|[{}]/.test(path) || (path.length > 1 && path.endsWith("/"))) {
      return { error: "Enter a clean absolute path, optionally containing {label}." };
    }
  }
  if (key.id === "rstorrent.alt.schedule" && value && !validSchedule(value)) {
    return { error: "Enter days and hours such as mon-fri 09:00-18:00." };
  }
  return { value };
}
