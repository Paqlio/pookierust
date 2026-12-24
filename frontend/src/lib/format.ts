export function formatNumber(value: unknown, digits = 0): string {
  const n = Number(value);
  if (!Number.isFinite(n)) return '—';
  return n.toLocaleString('pl-PL', { maximumFractionDigits: digits });
}

export function formatMoney(value: unknown, currency = 'monet'): string {
  return `${formatNumber(value)} ${currency}`;
}

export function formatPercent(value: unknown, digits = 1): string {
  const n = Number(value);
  if (!Number.isFinite(n)) return '—';
  return `${(n * 100).toFixed(digits)}%`;
}

export function formatBytes(value: unknown): string {
  const n = Number(value);
  if (!Number.isFinite(n) || n <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const index = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
  return `${(n / Math.pow(1024, index)).toFixed(index === 0 ? 0 : 1)} ${units[index]}`;
}

export function formatMs(value: unknown): string {
  const n = Number(value);
  if (!Number.isFinite(n) || n < 0) return 'niedostępne';
  if (n < 1000) return `${Math.round(n)} ms`;
  const seconds = n / 1000;
  if (seconds < 60) return `${seconds.toFixed(1)} s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min ${Math.round(seconds % 60)} s`;
  const hours = Math.floor(minutes / 60);
  if (hours < 48) return `${hours} h ${minutes % 60} min`;
  return `${Math.floor(hours / 24)} d ${hours % 24} h`;
}

export function formatDate(value: unknown, style: 'short' | 'long' | 'time' = 'short'): string {
  const n = Number(value);
  if (!Number.isFinite(n) || n <= 0) return '—';
  const ms = n < 10_000_000_000 ? n * 1000 : n;
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return '—';
  if (style === 'time') return date.toLocaleTimeString('pl-PL', { hour: '2-digit', minute: '2-digit', second: '2-digit' });
  if (style === 'long') return date.toLocaleString('pl-PL', { dateStyle: 'medium', timeStyle: 'medium' });
  return date.toLocaleString('pl-PL', { dateStyle: 'short', timeStyle: 'short' });
}

export function relativeTime(value: unknown): string {
  const n = Number(value);
  if (!Number.isFinite(n) || n <= 0) return '—';
  const seconds = n < 10_000_000_000 ? n : Math.floor(n / 1000);
  const diff = seconds - Math.floor(Date.now() / 1000);
  const abs = Math.abs(diff);
  const formatter = new Intl.RelativeTimeFormat('pl-PL', { numeric: 'auto' });
  if (abs < 60) return formatter.format(diff, 'second');
  if (abs < 3600) return formatter.format(Math.round(diff / 60), 'minute');
  if (abs < 86400) return formatter.format(Math.round(diff / 3600), 'hour');
  return formatter.format(Math.round(diff / 86400), 'day');
}

export function humanizeKey(key: string): string {
  return key
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/[._-]+/g, ' ')
    .replace(/^./, ch => ch.toUpperCase());
}

export function downloadFile(filename: string, content: string | Blob, type = 'application/json'): void {
  const blob = content instanceof Blob ? content : new Blob([content], { type });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  URL.revokeObjectURL(url);
}

export function toCsv(rows: Array<Record<string, unknown>>, columns: string[]): string {
  const escape = (value: unknown) => {
    const text = value === null || value === undefined ? '' : typeof value === 'object' ? JSON.stringify(value) : String(value);
    return /[",\n;]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
  };
  return '\uFEFF' + [columns.map(escape).join(';'), ...rows.map(row => columns.map(column => escape(row[column])).join(';'))].join('\r\n');
}

export function cx(...values: Array<string | false | null | undefined>): string {
  return values.filter(Boolean).join(' ');
}
