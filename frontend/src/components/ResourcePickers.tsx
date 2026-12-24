import React, { useMemo, useState } from 'react';
import { Check, ChevronDown, Hash, Search, User, X } from 'lucide-react';
import { useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx } from '../lib/format';

interface ResourceOption { id: string; name: string; meta?: string; color?: string; avatar?: string; icon?: React.ReactNode; }

export function useGuildResources(kind: 'users' | 'channels' | 'roles') {
  const { selectedGuildId } = useApp();
  const path = selectedGuildId ? `/api/v1/guilds/${selectedGuildId}/${kind}?limit=100` : null;
  const apiState = useApi<any>(path, { live: false });
  const options = useMemo<ResourceOption[]>(() => {
    const data = apiState.data;
    const list = Array.isArray(data) ? data : data?.items || data?.users || data?.channels || data?.roles || [];
    return list.map((item: any) => {
      if (kind === 'users') return { id: String(item.id), name: item.displayName || item.name || item.username || item.id, avatar: item.avatar, meta: item.highestRole || `ID ${item.id}`, icon: <User size={13} /> };
      if (kind === 'channels') return { id: String(item.id), name: `${item.type === 'voice' ? '🔊 ' : '#'}${item.name}`, meta: `${item.type || 'text'} • ID ${item.id}`, icon: <Hash size={13} /> };
      return { id: String(item.id), name: item.name || item.id, color: item.color, meta: `ID ${item.id}`, icon: <span className="w-2.5 h-2.5 rounded-full inline-block" style={{ background: item.color || 'var(--app-muted)' }} /> };
    });
  }, [apiState.data, kind]);
  return { options, loading: apiState.loading, error: apiState.error };
}

export function DiscordResourcePicker({ kind, value, onChange, multiple = false, placeholder, label, disabled }: {
  kind: 'users' | 'channels' | 'roles';
  value: string | string[];
  onChange: (value: any) => void;
  multiple?: boolean;
  placeholder?: string;
  label?: string;
  disabled?: boolean;
}) {
  const { options, loading } = useGuildResources(kind);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const selectedIds = Array.isArray(value) ? value : value ? [value] : [];
  const filtered = options.filter(option => !query || option.name.toLowerCase().includes(query.toLowerCase()) || option.id.includes(query) || (option.meta || '').toLowerCase().includes(query.toLowerCase())).slice(0, 80);
  const toggle = (id: string) => {
    if (multiple) {
      const next = selectedIds.includes(id) ? selectedIds.filter(item => item !== id) : [...selectedIds, id];
      onChange(next);
    } else {
      onChange(id);
      setOpen(false);
    }
  };
  const selected = options.filter(option => selectedIds.includes(option.id));
  return (
    <div className="relative">
      {label && <div className="text-xs font-medium text-base-content/80 mb-1">{label}</div>}
      <button type="button" className="input input-bordered input-sm w-full flex items-center gap-2 text-left" disabled={disabled} onClick={() => setOpen(value => !value)} aria-haspopup="listbox" aria-expanded={open}>
        <span className="grow truncate text-xs">{selected.length ? selected.map(item => item.name).join(', ') : selectedIds.join(', ') || placeholder || 'Wybierz…'}</span>
        {selectedIds.length > 0 && !disabled && <span role="button" tabIndex={0} className="text-base-content/40" onClick={event => { event.stopPropagation(); onChange(multiple ? [] : ''); }}><X size={12} /></span>}
        <ChevronDown size={13} className="text-base-content/40" />
      </button>
      {open && (
        <div className="absolute z-50 mt-1 w-full max-h-72 overflow-auto panel shadow-2xl p-2" role="listbox">
          <label className="input input-bordered input-xs flex items-center gap-1.5 mb-1.5"><Search size={11} /><input className="grow bg-transparent outline-none" value={query} onChange={event => setQuery(event.target.value)} placeholder="Szukaj po nazwie lub ID…" autoFocus /></label>
          {loading && <div className="text-xs text-base-content/50 p-2">Ładowanie…</div>}
          {!loading && filtered.length === 0 && <div className="text-xs text-base-content/50 p-2">Brak wyników.</div>}
          {filtered.map(option => {
            const active = selectedIds.includes(option.id);
            return (
              <button key={option.id} type="button" role="option" aria-selected={active} className={cx('w-full flex items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-base-300', active && 'bg-primary/10')} onClick={() => toggle(option.id)}>
                {option.avatar ? <img src={option.avatar} alt="" className="w-5 h-5 rounded-full object-cover" /> : option.icon}
                <span className="min-w-0 grow"><span className="block truncate font-medium">{option.name}</span>{option.meta && <span className="block text-[10px] text-base-content/45 truncate">{option.meta}</span>}</span>
                {active && <Check size={12} className="text-primary" />}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function UserPicker(props: { value: string; onChange: (id: string) => void; label?: string; placeholder?: string }) {
  return <DiscordResourcePicker kind="users" {...props} />;
}
export function ChannelPicker(props: { value: string; onChange: (id: string) => void; label?: string; placeholder?: string }) {
  return <DiscordResourcePicker kind="channels" {...props} />;
}
export function RolePicker(props: { value: string; onChange: (id: string) => void; label?: string; placeholder?: string }) {
  return <DiscordResourcePicker kind="roles" {...props} />;
}
