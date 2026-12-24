import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle, ArrowDown, ArrowUp, Check, ChevronDown, ChevronLeft, ChevronRight, CircleAlert,
  Columns3, Download, Eye, EyeOff, GripVertical, Info, Loader2, RefreshCw, Search, X,
} from 'lucide-react';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, toCsv } from '../lib/format';

export function PageHeader({ title, description, actions, breadcrumbs }: {
  title: string; description?: string; actions?: React.ReactNode; breadcrumbs?: React.ReactNode;
}) {
  return (
    <div className="mb-4">
      {breadcrumbs}
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h1 className="font-semibold leading-tight">{title}</h1>
          {description && <p className="text-sm text-base-content/60 mt-1 max-w-3xl">{description}</p>}
        </div>
        {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
    </div>
  );
}

export function PageActions({ children }: { children: React.ReactNode }) {
  return <div className="flex flex-wrap items-center gap-2">{children}</div>;
}

export function StatCard({ label, value, hint, icon, trend, tone = 'default', loading }: {
  label: string; value: React.ReactNode; hint?: React.ReactNode; icon?: React.ReactNode; trend?: React.ReactNode;
  tone?: 'default' | 'primary' | 'success' | 'warning' | 'error'; loading?: boolean;
}) {
  const toneClass = tone === 'primary' ? 'text-primary' : tone === 'success' ? 'text-success' : tone === 'warning' ? 'text-warning' : tone === 'error' ? 'text-error' : 'text-base-content';
  return (
    <div className="panel p-4 min-h-[98px]">
      <div className="flex items-start justify-between gap-2">
        <span className="text-[11px] uppercase tracking-wider text-base-content/55 font-medium">{label}</span>
        {icon && <span className="text-base-content/45">{icon}</span>}
      </div>
      {loading ? <div className="app-skeleton h-7 w-24 mt-2" /> : <div className={cx('text-2xl font-semibold mt-1 tabular-nums', toneClass)}>{value}</div>}
      <div className="flex items-center justify-between gap-2 mt-1.5">
        {hint ? <span className="text-[11px] text-base-content/55 leading-snug">{hint}</span> : <span />}
        {trend && <span className="text-[11px] text-base-content/60">{trend}</span>}
      </div>
    </div>
  );
}

export function SearchInput({ value, onChange, placeholder = 'Szukaj…', className, onClear }: {
  value: string; onChange: (value: string) => void; placeholder?: string; className?: string; onClear?: () => void;
}) {
  return (
    <label className={cx('input input-bordered input-sm flex items-center gap-2 w-full max-w-sm', className)}>
      <Search size={14} className="text-base-content/50 shrink-0" />
      <input className="grow bg-transparent outline-none" value={value} onChange={event => onChange(event.target.value)} placeholder={placeholder} aria-label={placeholder} />
      {value && (
        <button type="button" className="btn btn-ghost btn-xs btn-circle" onClick={() => { onChange(''); onClear?.(); }} aria-label="Wyczyść wyszukiwanie">
          <X size={12} />
        </button>
      )}
    </label>
  );
}

export function FilterBar({ children, onReset, actions }: { children: React.ReactNode; onReset?: () => void; actions?: React.ReactNode }) {
  return (
    <div className="panel-subtle p-3 mb-3 flex flex-wrap items-end gap-2.5">
      <div className="flex flex-wrap items-end gap-2.5 grow">{children}</div>
      {actions && <div className="flex items-center gap-2">{actions}</div>}
      {onReset && (
        <button type="button" className="btn btn-ghost btn-sm" onClick={onReset}>
          <RefreshCw size={13} /> Resetuj
        </button>
      )}
    </div>
  );
}

export function FormField({ label, description, error, required, hint, children, htmlFor, className }: {
  label: string; description?: string; error?: string; required?: boolean; hint?: React.ReactNode; children: React.ReactNode; htmlFor?: string; className?: string;
}) {
  return (
    <div className={cx('space-y-1.5', className)}>
      <label className="block text-xs font-medium text-base-content/80" htmlFor={htmlFor}>
        {label} {required && <span className="text-error">*</span>}
      </label>
      {description && <p className="text-[11px] text-base-content/55 leading-snug">{description}</p>}
      {children}
      {error ? <p className="text-[11px] text-error flex items-center gap-1"><CircleAlert size={12} /> {error}</p> : hint ? <p className="text-[11px] text-base-content/45">{hint}</p> : null}
    </div>
  );
}

export function SettingsSection({ title, description, actions, children, defaultOpen = true }: {
  title: string; description?: string; actions?: React.ReactNode; children: React.ReactNode; defaultOpen?: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <section className="panel overflow-hidden">
      <div className="flex items-start justify-between gap-3 p-4">
        <button type="button" className="flex items-start gap-2 text-left min-w-0" onClick={() => setOpen(value => !value)} aria-expanded={open}>
          <ChevronDown size={16} className={cx('mt-0.5 transition-transform', !open && '-rotate-90')} />
          <span>
            <span className="font-semibold text-sm block">{title}</span>
            {description && <span className="text-xs text-base-content/55 block mt-0.5">{description}</span>}
          </span>
        </button>
        {actions && <div className="flex items-center gap-2 shrink-0">{actions}</div>}
      </div>
      {open && <div className="px-4 pb-4 border-t border-base-300/70 pt-4">{children}</div>}
    </section>
  );
}

const STATUS_MAP: Record<string, { label: string; className: string }> = {
  healthy: { label: 'Healthy', className: 'badge-success' },
  connected: { label: 'Connected', className: 'badge-success' },
  active: { label: 'Active', className: 'badge-success' },
  enabled: { label: 'Enabled', className: 'badge-success' },
  ok: { label: 'OK', className: 'badge-success' },
  success: { label: 'Success', className: 'badge-success' },
  running: { label: 'Running', className: 'badge-info' },
  idle: { label: 'Idle', className: 'badge-ghost' },
  stopped: { label: 'Stopped', className: 'badge-ghost' },
  stoppable: { label: 'Stopping', className: 'badge-warning' },
  degraded: { label: 'Degraded', className: 'badge-warning' },
  reconnecting: { label: 'Reconnecting', className: 'badge-warning' },
  disabled: { label: 'Disabled', className: 'badge-ghost' },
  offline: { label: 'Offline', className: 'badge-error' },
  unhealthy: { label: 'Unhealthy', className: 'badge-error' },
  error: { label: 'Error', className: 'badge-error' },
  failed: { label: 'Failed', className: 'badge-error' },
  misconfigured: { label: 'Misconfigured', className: 'badge-warning' },
  missing_permissions: { label: 'Missing Permissions', className: 'badge-error' },
  dependency_unavailable: { label: 'Dependency Unavailable', className: 'badge-warning' },
};

export function StatusIndicator({ status, label, className }: { status: string; label?: string; className?: string }) {
  const key = String(status || '').toLowerCase().replace(/\s+/g, '_');
  const meta = STATUS_MAP[key] || { label: status || 'unknown', className: 'badge-ghost' };
  return <span className={cx('badge badge-sm gap-1.5 whitespace-nowrap', meta.className, className)}><span className="app-toggle-dot bg-current" />{label || meta.label}</span>;
}

export function LoadingState({ label = 'Ładowanie danych…', className }: { label?: string; className?: string }) {
  return (
    <div className={cx('flex items-center justify-center gap-2 py-10 text-sm text-base-content/60', className)} role="status">
      <Loader2 size={16} className="animate-spin" /> {label}
    </div>
  );
}

export function Skeleton({ rows = 4, className }: { rows?: number; className?: string }) {
  return (
    <div className={cx('space-y-2', className)} aria-hidden="true">
      {Array.from({ length: rows }).map((_, index) => <div key={index} className="app-skeleton h-8 w-full" />)}
    </div>
  );
}

export function EmptyState({ title, description, action, icon }: { title: string; description?: string; action?: React.ReactNode; icon?: React.ReactNode }) {
  return (
    <div className="panel p-8 text-center">
      <div className="mx-auto mb-3 text-base-content/35">{icon || <Columns3 size={28} />}</div>
      <div className="font-semibold">{title}</div>
      {description && <p className="text-sm text-base-content/55 mt-1 max-w-md mx-auto">{description}</p>}
      {action && <div className="mt-4 flex justify-center">{action}</div>}
    </div>
  );
}

export function ErrorState({ title = 'Nie udało się wczytać danych', error, onRetry, permission }: {
  title?: string; error?: string | Error | null; onRetry?: () => void; permission?: boolean;
}) {
  const message = error instanceof Error ? error.message : error || 'Nieznany błąd.';
  return (
    <div className="panel p-6 border-error/40">
      <div className="flex items-start gap-3">
        <AlertTriangle size={20} className="text-error mt-0.5 shrink-0" />
        <div className="min-w-0">
          <div className="font-semibold">{permission ? 'Brak uprawnień' : title}</div>
          <p className="text-sm text-base-content/65 mt-1">{permission ? 'Twoja rola nie ma dostępu do tego widoku. Poproś administratora o odpowiednie uprawnienie.' : message}</p>
          {onRetry && !permission && (
            <button type="button" className="btn btn-sm btn-outline mt-3" onClick={onRetry}><RefreshCw size={13} /> Spróbuj ponownie</button>
          )}
        </div>
      </div>
    </div>
  );
}

export function Pagination({ page, pageSize, total, onPageChange, loading }: {
  page: number; pageSize: number; total: number; onPageChange: (page: number) => void; loading?: boolean;
}) {
  const pages = Math.max(1, Math.ceil(total / Math.max(1, pageSize)));
  const current = Math.min(Math.max(1, page), pages);
  const start = total === 0 ? 0 : (current - 1) * pageSize + 1;
  const end = Math.min(total, current * pageSize);
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 pt-2 text-xs text-base-content/60">
      <span>{total > 0 ? `${start}–${end} z ${total}` : 'Brak wyników'}{loading ? ' • odświeżanie…' : ''}</span>
      <div className="flex items-center gap-1">
        <button type="button" className="btn btn-ghost btn-xs" disabled={current <= 1 || loading} onClick={() => onPageChange(current - 1)} aria-label="Poprzednia strona"><ChevronLeft size={14} /></button>
        <span className="px-2 tabular-nums">Strona {current} / {pages}</span>
        <button type="button" className="btn btn-ghost btn-xs" disabled={current >= pages || loading} onClick={() => onPageChange(current + 1)} aria-label="Następna strona"><ChevronRight size={14} /></button>
      </div>
    </div>
  );
}

export function ConfirmDialog({ open, title, description, confirmLabel = 'Potwierdź', tone = 'danger', busy, onConfirm, onCancel, children }: {
  open: boolean; title: string; description?: string; confirmLabel?: string; tone?: 'danger' | 'primary' | 'success';
  busy?: boolean; onConfirm: () => void; onCancel: () => void; children?: React.ReactNode;
}) {
  const confirmRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') onCancel(); };
    window.addEventListener('keydown', onKey);
    window.setTimeout(() => confirmRef.current?.focus(), 20);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onCancel]);
  if (!open) return null;
  return (
    <div className="modal modal-open" role="dialog" aria-modal="true" aria-label={title}>
      <div className="modal-box max-w-md">
        <h3 className="font-semibold text-base">{title}</h3>
        {description && <p className="py-2 text-sm text-base-content/65 whitespace-pre-line">{description}</p>}
        {children}
        <div className="modal-action">
          <button type="button" className="btn btn-ghost btn-sm" onClick={onCancel} disabled={busy}>Anuluj</button>
          <button ref={confirmRef} type="button" className={cx('btn btn-sm', tone === 'danger' ? 'btn-error' : tone === 'success' ? 'btn-success' : 'btn-primary')} onClick={onConfirm} disabled={busy}>
            {busy && <Loader2 size={13} className="animate-spin" />} {confirmLabel}
          </button>
        </div>
      </div>
      <div className="modal-backdrop" onClick={onCancel} />
    </div>
  );
}

export function DetailDrawer({ open, title, subtitle, children, footer, onClose, width }: {
  open: boolean; title: string; subtitle?: string; children: React.ReactNode; footer?: React.ReactNode; onClose: () => void; width?: number;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const previous = document.activeElement as HTMLElement | null;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.stopPropagation(); onClose(); }
      if (event.key === 'Tab' && panelRef.current) {
        const focusable = panelRef.current.querySelectorAll<HTMLElement>('button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])');
        if (focusable.length > 0) {
          const first = focusable[0], last = focusable[focusable.length - 1];
          if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
          else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
        }
      }
    };
    window.addEventListener('keydown', onKey);
    window.setTimeout(() => panelRef.current?.querySelector<HTMLElement>('button, input, select')?.focus(), 30);
    return () => { window.removeEventListener('keydown', onKey); previous?.focus?.(); };
  }, [open, onClose]);
  if (!open) return null;
  return (
    <>
      <div className="app-drawer-backdrop" onClick={onClose} />
      <aside ref={panelRef} className="app-drawer" style={width ? { width: `min(${width}px, 100vw)` } : undefined} role="dialog" aria-modal="true" aria-label={title}>
        <div className="sticky top-0 z-10 flex items-start justify-between gap-3 px-5 py-4 border-b border-base-300 bg-base-100/95 backdrop-blur">
          <div className="min-w-0">
            <h2 className="font-semibold text-base truncate">{title}</h2>
            {subtitle && <p className="text-xs text-base-content/55 mt-0.5 truncate">{subtitle}</p>}
          </div>
          <button type="button" className="btn btn-ghost btn-sm btn-circle" onClick={onClose} aria-label="Zamknij panel szczegółów"><X size={16} /></button>
        </div>
        <div className="p-5 space-y-4">{children}</div>
        {footer && <div className="sticky bottom-0 bg-base-100/95 backdrop-blur border-t border-base-300 px-5 py-3">{footer}</div>}
      </aside>
    </>
  );
}

export function ChartContainer({ title, subtitle, actions, loading, empty, children, height = 210 }: {
  title: string; subtitle?: string; actions?: React.ReactNode; loading?: boolean; empty?: boolean; children: React.ReactNode; height?: number;
}) {
  return (
    <div className="panel p-4">
      <div className="flex items-start justify-between gap-2 mb-2">
        <div>
          <div className="font-semibold text-sm">{title}</div>
          {subtitle && <div className="text-[11px] text-base-content/55">{subtitle}</div>}
        </div>
        {actions}
      </div>
      {loading ? <div className="app-skeleton w-full" style={{ height }} /> : empty ? (
        <div className="flex items-center justify-center text-xs text-base-content/45 border border-dashed border-base-300 rounded-lg" style={{ height }}>Brak danych w wybranym zakresie</div>
      ) : <div style={{ minHeight: height }}>{children}</div>}
    </div>
  );
}

export function BarChart({ data, labelKey = 'label', valueKey = 'value', valueFormatter, color = 'var(--app-primary)' }: {
  data: Array<Record<string, any>>; labelKey?: string; valueKey?: string; valueFormatter?: (value: number) => string; color?: string;
}) {
  if (!data.length) return null;
  const max = Math.max(1, ...data.map(item => Number(item[valueKey] || 0)));
  return (
    <div className="space-y-2.5">
      {data.slice(0, 14).map((item, index) => {
        const value = Number(item[valueKey] || 0);
        const percent = Math.max(1, Math.round(value / max * 100));
        return (
          <div key={index} className="text-xs">
            <div className="flex items-center justify-between gap-2 mb-1">
              <span className="truncate text-base-content/75">{String(item[labelKey] ?? '—')}</span>
              <span className="tabular-nums text-base-content/60">{valueFormatter ? valueFormatter(value) : value.toLocaleString('pl-PL')}</span>
            </div>
            <div className="app-progress"><span style={{ width: `${percent}%`, background: color }} /></div>
          </div>
        );
      })}
    </div>
  );
}

export function LineChart({ points, valueFormatter, height = 180 }: {
  points: Array<{ label: string; value: number }>; valueFormatter?: (value: number) => string; height?: number;
}) {
  if (points.length === 0) return null;
  const width = 640;
  const padding = 24;
  const max = Math.max(1, ...points.map(point => point.value));
  const stepX = points.length > 1 ? (width - padding * 2) / (points.length - 1) : 0;
  const coords = points.map((point, index) => [padding + index * stepX, height - padding - (point.value / max) * (height - padding * 2)] as const);
  const path = coords.map(([x, y], index) => `${index === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`).join(' ');
  const area = `${path} L${coords[coords.length - 1][0].toFixed(1)},${height - padding} L${coords[0][0].toFixed(1)},${height - padding} Z`;
  return (
    <svg viewBox={`0 0 ${width} ${height}`} className="w-full" style={{ height }} role="img" aria-label="Wykres liniowy">
      {[0, 0.25, 0.5, 0.75, 1].map(ratio => {
        const y = height - padding - ratio * (height - padding * 2);
        return <line key={ratio} x1={padding} x2={width - padding} y1={y} y2={y} stroke="var(--app-border-color)" strokeOpacity="0.55" strokeDasharray="3 4" />;
      })}
      <path d={area} fill="var(--app-primary)" fillOpacity="0.09" />
      <path d={path} fill="none" stroke="var(--app-primary)" strokeWidth="2.2" strokeLinejoin="round" strokeLinecap="round" />
      {coords.map(([x, y], index) => (
        <circle key={index} cx={x} cy={y} r="3" fill="var(--app-primary)">
          <title>{`${points[index].label}: ${valueFormatter ? valueFormatter(points[index].value) : points[index].value}`}</title>
        </circle>
      ))}
      {points.map((point, index) => {
        if (points.length > 8 && index !== 0 && index !== points.length - 1 && index !== Math.floor(points.length / 2)) return null;
        const x = coords[index][0];
        return <text key={`${point.label}-${index}`} x={x} y={height - 6} textAnchor={index === 0 ? 'start' : index === points.length - 1 ? 'end' : 'middle'} fontSize="10" fill="var(--app-muted)">{point.label}</text>;
      })}
    </svg>
  );
}

export function ActivityTimeline({ items, onSelect, emptyText = 'Brak zdarzeń.' }: {
  items: Array<{ id: string; title: string; detail?: string; timestamp: number; module?: string; category?: string; actorId?: string; userId?: string; link?: string | null }>;
  onSelect?: (item: any) => void; emptyText?: string;
}) {
  if (!items.length) return <div className="text-sm text-base-content/50 py-6 text-center">{emptyText}</div>;
  return (
    <ol className="relative border-l border-base-300 ml-2 space-y-3.5">
      {items.map(item => (
        <li key={item.id} className="ml-4 relative">
          <span className="absolute -left-[21px] top-1.5 w-2.5 h-2.5 rounded-full bg-primary border-2 border-base-100" />
          <button type="button" className={cx('w-full text-left rounded-lg px-2 py-1.5 -mx-2', onSelect && 'hover:bg-base-300/60')} onClick={() => onSelect?.(item)}>
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <span className="font-medium">{item.title}</span>
              {item.category && <span className="badge badge-ghost badge-xs">{item.category}</span>}
              {item.module && <span className="badge badge-outline badge-xs">{item.module}</span>}
              <span className="text-base-content/45">{formatDate(item.timestamp, 'short')}</span>
            </div>
            {item.detail && <div className="text-xs text-base-content/60 mt-0.5 break-words">{item.detail}</div>}
          </button>
        </li>
      ))}
    </ol>
  );
}

export interface Column<T> {
  key: string;
  header: string;
  render?: (row: T) => React.ReactNode;
  sortable?: boolean;
  width?: number;
  align?: 'left' | 'right' | 'center';
  hideByDefault?: boolean;
}

interface TablePrefs {
  hidden: string[];
  order: string[];
  widths: Record<string, number>;
  compact: boolean;
  views: Record<string, { hidden?: string[]; order?: string[]; sort?: { key: string; dir: 'asc' | 'desc' } | null; pageSize?: number }>;
}

export function DataTable<T extends Record<string, any>>({
  tableId, columns, rows, rowKey, loading, error, total, page, pageSize, onPageChange, sort, onSortChange,
  onRowClick, selectable, selected, onSelectedChange, bulkActions, exportName = 'dane', filters, emptyTitle = 'Brak danych',
  emptyHint, onRefresh, refreshing, rowActions,
}: {
  tableId: string; columns: Column<T>[]; rows: T[]; rowKey: (row: T, index: number) => string; loading?: boolean; error?: Error | string | null;
  total?: number; page?: number; pageSize?: number; onPageChange?: (page: number) => void;
  sort?: { key: string; dir: 'asc' | 'desc' } | null; onSortChange?: (sort: { key: string; dir: 'asc' | 'desc' } | null) => void;
  onRowClick?: (row: T) => void; selectable?: boolean; selected?: Set<string>; onSelectedChange?: (selected: Set<string>) => void;
  bulkActions?: React.ReactNode; exportName?: string; filters?: React.ReactNode; emptyTitle?: string; emptyHint?: string;
  onRefresh?: () => void; refreshing?: boolean; rowActions?: (row: T) => React.ReactNode;
}) {
  const { preferences, updatePreferences } = useApp();
  const allPrefs = (preferences.tablePreferences || {}) as Record<string, TablePrefs>;
  const stored = allPrefs[tableId] || { hidden: [], order: [], widths: {}, compact: false, views: {} };
  const [menuOpen, setMenuOpen] = useState(false);
  const [viewName, setViewName] = useState('');
  const [localCompact, setLocalCompact] = useState<boolean | null>(null);
  const [localHidden, setLocalHidden] = useState<string[] | null>(null);
  const [localOrder, setLocalOrder] = useState<string[] | null>(null);
  const hidden = localHidden ?? stored.hidden ?? columns.filter(column => column.hideByDefault).map(column => column.key);
  const order = localOrder ?? stored.order ?? columns.map(column => column.key);
  const compact = localCompact ?? stored.compact ?? false;
  const saveTablePrefs = (patch: Partial<TablePrefs>) => {
    const next: TablePrefs = { hidden, order, widths: stored.widths || {}, compact, views: stored.views || {}, ...patch };
    void updatePreferences({ tablePreferences: { ...allPrefs, [tableId]: next } });
  };
  const orderedColumns = useMemo(() => {
    const map = new Map(columns.map(column => [column.key, column]));
    const ordered = order.map(key => map.get(key)).filter(Boolean) as Column<T>[];
    for (const column of columns) if (!ordered.includes(column)) ordered.push(column);
    return ordered.filter(column => !hidden.includes(column.key));
  }, [columns, order, hidden]);
  const selection = selected || new Set<string>();
  const allSelected = rows.length > 0 && rows.every((row, index) => selection.has(rowKey(row, index)));
  const toggleAll = () => {
    const next = new Set(selection);
    if (allSelected) rows.forEach((row, index) => next.delete(rowKey(row, index)));
    else rows.forEach((row, index) => next.add(rowKey(row, index)));
    onSelectedChange?.(next);
  };
  const toggleRow = (row: T, index: number) => {
    const next = new Set(selection);
    const key = rowKey(row, index);
    if (next.has(key)) next.delete(key); else next.add(key);
    onSelectedChange?.(next);
  };
  const exportRows = () => {
    const source = selection.size > 0 ? rows.filter((row, index) => selection.has(rowKey(row, index))) : rows;
    if (exportName.endsWith('.json')) {
      downloadFile(exportName, JSON.stringify(source, null, 2));
    } else {
      const keys = orderedColumns.map(column => column.key);
      const simple = source.map(row => {
        const out: Record<string, unknown> = {};
        for (const column of orderedColumns) {
          if (!column.render) out[column.key] = row[column.key] === undefined ? '' : row[column.key];
        }
        return out;
      });
      downloadFile(exportName.replace(/\.json$/, '') + '.csv', toCsv(simple, keys), 'text/csv;charset=utf-8');
    }
  };
  const moveColumn = (key: string, direction: -1 | 1) => {
    const list = [...order];
    const index = list.indexOf(key);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= list.length) return;
    [list[index], list[target]] = [list[target], list[index]];
    setLocalOrder(list);
    saveTablePrefs({ order: list });
  };
  const effectivePageSize = pageSize || total || Math.max(1, rows.length);
  const effectivePage = page || 1;
  const effectiveTotal = total ?? rows.length;
  return (
    <div>
      {filters}
      <div className="flex flex-wrap items-center justify-between gap-2 mb-2">
        <div className="flex flex-wrap items-center gap-2">
          {bulkActions && selection.size > 0 && <div className="flex items-center gap-2 text-xs"><span className="badge badge-primary badge-sm">Wybrano {selection.size}</span>{bulkActions}</div>}
          {onRefresh && <button type="button" className="btn btn-ghost btn-xs" onClick={onRefresh} disabled={refreshing}><RefreshCw size={13} className={refreshing ? 'animate-spin' : ''} /> Odśwież</button>}
        </div>
        <div className="flex items-center gap-1.5 relative">
          <button type="button" className="btn btn-ghost btn-xs" onClick={() => setLocalCompact(value => !(value ?? compact))} aria-pressed={compact}>
            {compact ? 'Kompaktowy' : 'Standardowy'}
          </button>
          <button type="button" className="btn btn-ghost btn-xs" onClick={exportRows}><Download size={13} /> Eksport</button>
          <button type="button" className="btn btn-ghost btn-xs" onClick={() => setMenuOpen(value => !value)} aria-expanded={menuOpen}><Columns3 size={13} /> Kolumny</button>
          {menuOpen && (
            <div className="absolute right-0 top-8 z-30 w-72 max-h-96 overflow-auto panel p-3 shadow-xl" onMouseLeave={() => setMenuOpen(false)}>
              <div className="text-xs font-semibold mb-2">Widoczność i kolejność kolumn</div>
              {order.map(key => {
                const column = columns.find(item => item.key === key);
                if (!column) return null;
                const isHidden = hidden.includes(key);
                return (
                  <div key={key} className="flex items-center gap-1 py-1 text-xs">
                    <GripVertical size={12} className="text-base-content/30" />
                    <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => { const next = isHidden ? hidden.filter(k => k !== key) : [...hidden, key]; setLocalHidden(next); saveTablePrefs({ hidden: next }); }} aria-label={isHidden ? 'Pokaż kolumnę' : 'Ukryj kolumnę'}>
                      {isHidden ? <EyeOff size={12} /> : <Eye size={12} />}
                    </button>
                    <span className="grow truncate">{column.header}</span>
                    <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => moveColumn(key, -1)} aria-label="Przesuń w lewo"><ArrowUp size={11} /></button>
                    <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => moveColumn(key, 1)} aria-label="Przesuń w prawo"><ArrowDown size={11} /></button>
                  </div>
                );
              })}
              <div className="border-t border-base-300 mt-2 pt-2">
                <div className="text-xs font-semibold mb-1">Zapisane widoki</div>
                <div className="flex gap-1">
                  <input className="input input-bordered input-xs" placeholder="Nazwa widoku" value={viewName} onChange={event => setViewName(event.target.value)} />
                  <button type="button" className="btn btn-xs" onClick={() => { if (!viewName.trim()) return; saveTablePrefs({ views: { ...(stored.views || {}), [viewName.trim()]: { hidden, order, sort, pageSize } } }); setViewName(''); }}>Zapisz</button>
                </div>
                <div className="flex flex-wrap gap-1 mt-2">
                  {Object.keys(stored.views || {}).map(name => (
                    <button key={name} type="button" className="badge badge-outline badge-sm cursor-pointer" onClick={() => {
                      const view = stored.views[name];
                      setLocalHidden(view.hidden || []); setLocalOrder(view.order || order);
                      saveTablePrefs({ hidden: view.hidden || [], order: view.order || order });
                      if (view.sort && onSortChange) onSortChange(view.sort);
                    }}>{name}</button>
                  ))}
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
      {error ? <ErrorState error={error} onRetry={onRefresh} /> : (
        <div className="app-table-wrap">
          <table className={cx('app-table', compact && 'compact')}>
            <thead>
              <tr>
                {selectable && <th className="w-8"><input type="checkbox" className="checkbox checkbox-xs" checked={allSelected} onChange={toggleAll} aria-label="Zaznacz wszystkie" /></th>}
                {orderedColumns.map(column => (
                  <th key={column.key} style={{ width: column.width || stored.widths?.[column.key] || undefined, textAlign: column.align || 'left' }}>
                    {column.sortable && onSortChange ? (
                      <button type="button" className="inline-flex items-center gap-1 hover:text-base-content" onClick={() => {
                        if (!sort || sort.key !== column.key) onSortChange({ key: column.key, dir: 'asc' });
                        else if (sort.dir === 'asc') onSortChange({ key: column.key, dir: 'desc' });
                        else onSortChange(null);
                      }}>
                        {column.header}
                        {sort?.key === column.key ? (sort.dir === 'asc' ? <ArrowUp size={11} /> : <ArrowDown size={11} />) : null}
                      </button>
                    ) : column.header}
                  </th>
                ))}
                {rowActions && <th className="w-24">Akcje</th>}
              </tr>
            </thead>
            <tbody>
              {loading && rows.length === 0 ? (
                <tr><td colSpan={orderedColumns.length + (selectable ? 1 : 0) + (rowActions ? 1 : 0)}><Skeleton rows={5} /></td></tr>
              ) : rows.length === 0 ? (
                <tr><td colSpan={orderedColumns.length + (selectable ? 1 : 0) + (rowActions ? 1 : 0)}>
                  <div className="text-center py-8">
                    <div className="font-medium text-sm">{emptyTitle}</div>
                    {emptyHint && <div className="text-xs text-base-content/50 mt-1">{emptyHint}</div>}
                  </div>
                </td></tr>
              ) : rows.map((row, rowIndex) => {
                const key = rowKey(row, rowIndex);
                return (
                  <tr key={key} data-selected={selection.has(key)} className={onRowClick ? 'cursor-pointer' : ''} onClick={event => {
                    if ((event.target as HTMLElement).closest('button, input, a, select')) return;
                    onRowClick?.(row);
                  }}>
                    {selectable && <td onClick={event => event.stopPropagation()}><input type="checkbox" className="checkbox checkbox-xs" checked={selection.has(key)} onChange={() => toggleRow(row, rowIndex)} aria-label={`Zaznacz ${key}`} /></td>}
                    {orderedColumns.map(column => (
                      <td key={column.key} style={{ textAlign: column.align || 'left' }}>{column.render ? column.render(row) : String(row[column.key] ?? '—')}</td>
                    ))}
                    {rowActions && <td onClick={event => event.stopPropagation()}>{rowActions(row)}</td>}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {onPageChange && (
        <Pagination page={effectivePage} pageSize={effectivePageSize} total={effectiveTotal} onPageChange={onPageChange} loading={refreshing || loading} />
      )}
    </div>
  );
}

export function JsonBlock({ value, maxHeight = 280 }: { value: unknown; maxHeight?: number }) {
  return <pre className="app-pre" style={{ maxHeight }}>{typeof value === 'string' ? value : JSON.stringify(value, null, 2)}</pre>;
}

export function Notice({ kind = 'info', children }: { kind?: 'info' | 'warning' | 'error' | 'success'; children: React.ReactNode }) {
  const icon = kind === 'warning' || kind === 'error' ? <AlertTriangle size={15} /> : kind === 'success' ? <Check size={15} /> : <Info size={15} />;
  const cls = kind === 'error' ? 'border-error/40 text-error' : kind === 'warning' ? 'border-warning/40 text-warning' : kind === 'success' ? 'border-success/40 text-success' : 'border-info/40 text-info';
  return <div className={cx('flex items-start gap-2 rounded-lg border px-3 py-2 text-xs', cls)}>{icon}<div className="min-w-0">{children}</div></div>;
}
