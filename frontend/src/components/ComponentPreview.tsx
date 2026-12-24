import React, { useMemo, useState } from 'react';
import { AlertTriangle, CheckCircle2, Monitor, Moon, Smartphone, Sun } from 'lucide-react';
import { cx } from '../lib/format';

export type PreviewComponent =
  | { type: 'text'; content: string }
  | { type: 'section'; text: string; thumbnail?: string; description?: string }
  | { type: 'separator'; divider?: boolean }
  | { type: 'gallery'; items: Array<{ url: string; description?: string }> }
  | { type: 'file'; url: string; name?: string }
  | { type: 'button'; label: string; style?: 'primary' | 'secondary' | 'success' | 'danger' | 'link'; disabled?: boolean; url?: string }
  | { type: 'select'; placeholder?: string; options: string[] }
  | { type: 'actionRow'; components: PreviewComponent[] };

export interface PreviewContainer {
  accentColor?: string;
  components: PreviewComponent[];
}

export interface PreviewMessage {
  containers: PreviewContainer[];
  content?: string;
}

export function countPreviewComponents(message: PreviewMessage): number {
  let count = 0;
  const walk = (component: PreviewComponent) => {
    count += 1;
    if (component.type === 'actionRow') component.components.forEach(walk);
  };
  for (const container of message.containers) {
    count += 1;
    container.components.forEach(walk);
  }
  return count;
}

export function validatePreviewMessage(message: PreviewMessage): string[] {
  const errors: string[] = [];
  const total = countPreviewComponents(message);
  if (total > 40) errors.push(`Limit Components V2: ${total}/40 komponentów (wliczając zagnieżdżone).`);
  let chars = 0;
  const walk = (component: PreviewComponent, rowDepth = 0) => {
    if (component.type === 'text') {
      chars += component.content.length;
      if (component.content.length > 4000) errors.push('TextDisplay przekracza 4000 znaków.');
    } else if (component.type === 'section') {
      chars += component.text.length;
    } else if (component.type === 'actionRow') {
      if (component.components.length > 5) errors.push('ActionRow może zawierać maksymalnie 5 komponentów.');
      const buttons = component.components.filter(item => item.type === 'button');
      const selects = component.components.filter(item => item.type === 'select');
      if (buttons.length > 5) errors.push('ActionRow może zawierać maksymalnie 5 przycisków.');
      if (selects.length > 1 || (selects.length === 1 && component.components.length > 1)) errors.push('Select menu musi być jedynym elementem ActionRow.');
      component.components.forEach(child => walk(child, rowDepth + 1));
    } else if (component.type === 'select') {
      if (component.options.length === 0) errors.push('Select menu musi mieć co najmniej jedną opcję.');
      if (component.options.length > 25) errors.push('Select menu może mieć maksymalnie 25 opcji.');
    } else if (component.type === 'button' && component.url && component.style !== 'link') {
      errors.push('Przycisk z linkiem musi używać stylu link.');
    }
  };
  for (const container of message.containers) container.components.forEach(component => walk(component));
  if (chars > 4000) errors.push('Łączna długość tekstu przekracza zalecany limit jednego komunikatu.');
  return errors;
}

function DiscordButton({ component }: { component: Extract<PreviewComponent, { type: 'button' }> }) {
  const style = component.style || 'secondary';
  const cls = style === 'primary' ? 'bg-[#5865F2] text-white' : style === 'success' ? 'bg-[#248046] text-white' : style === 'danger' ? 'bg-[#DA373C] text-white' : style === 'link' ? 'bg-transparent text-[#00A8FC] border border-[#00A8FC]' : 'bg-[#4E5058] text-white';
  return <span className={cx('inline-flex items-center justify-center rounded px-3 py-1.5 text-xs font-medium', cls, component.disabled && 'opacity-50')}>{component.label}</span>;
}

function DiscordSelect({ component }: { component: Extract<PreviewComponent, { type: 'select' }> }) {
  return (
    <div className="w-full rounded bg-[#1E1F22] border border-white/10 px-3 py-2 text-xs text-white/65 flex items-center justify-between gap-2">
      <span>{component.placeholder || 'Wybierz opcję…'}</span><span>▾</span>
    </div>
  );
}

function renderComponent(component: PreviewComponent, index: number): React.ReactNode {
  switch (component.type) {
    case 'text':
      return <div key={index} className="text-[13px] leading-relaxed whitespace-pre-wrap break-words">{component.content}</div>;
    case 'section':
      return (
        <div key={index} className="flex items-start justify-between gap-3">
          <div className="text-[13px] leading-relaxed whitespace-pre-wrap break-words grow">{component.text}</div>
          {component.thumbnail && <img src={component.thumbnail} alt={component.description || ''} className="w-14 h-14 rounded-lg object-cover shrink-0" />}
        </div>
      );
    case 'separator':
      return <hr key={index} className="border-white/10 my-1" />;
    case 'gallery':
      return <div key={index} className="grid grid-cols-2 gap-2">{component.items.map((item, idx) => <img key={idx} src={item.url} alt={item.description || ''} className="w-full max-h-52 object-cover rounded-lg" />)}</div>;
    case 'file':
      return <div key={index} className="rounded bg-white/5 px-3 py-2 text-xs">📎 {component.name || component.url}</div>;
    case 'button':
      return <DiscordButton key={index} component={component} />;
    case 'select':
      return <DiscordSelect key={index} component={component} />;
    case 'actionRow':
      return <div key={index} className="flex flex-wrap gap-2 mt-1">{component.components.map((child, idx) => renderComponent(child, idx))}</div>;
    default:
      return null;
  }
}

export function DiscordComponentPreview({ message, title = 'Podgląd Components V2', onClose }: { message: PreviewMessage; title?: string; onClose?: () => void }) {
  const [previewTheme, setPreviewTheme] = useState<'dark' | 'light'>('dark');
  const [device, setDevice] = useState<'desktop' | 'mobile'>('desktop');
  const errors = useMemo(() => validatePreviewMessage(message), [message]);
  const count = useMemo(() => countPreviewComponents(message), [message]);
  return (
    <div className="panel overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5 border-b border-base-300">
        <div className="font-semibold text-sm">{title}</div>
        <div className="flex flex-wrap items-center gap-1.5">
          <span className={cx('badge badge-xs', errors.length > 0 ? 'badge-error' : 'badge-success')}>{errors.length > 0 ? <AlertTriangle size={10} /> : <CheckCircle2 size={10} />} {count}/40 komponentów</span>
          <button type="button" className="btn btn-ghost btn-xs" onClick={() => setPreviewTheme(previewTheme === 'dark' ? 'light' : 'dark')} title="Przełącz podgląd Discord">{previewTheme === 'dark' ? <Moon size={12} /> : <Sun size={12} />} {previewTheme === 'dark' ? 'Ciemny' : 'Jasny'}</button>
          <button type="button" className="btn btn-ghost btn-xs" onClick={() => setDevice(device === 'desktop' ? 'mobile' : 'desktop')} title="Zmiana szerokości podglądu">{device === 'desktop' ? <Monitor size={12} /> : <Smartphone size={12} />} {device === 'desktop' ? 'Desktop' : 'Mobile'}</button>
          {onClose && <button type="button" className="btn btn-ghost btn-xs" onClick={onClose}>Zamknij</button>}
        </div>
      </div>
      {errors.length > 0 && (
        <div className="px-4 py-2 bg-error/10 border-b border-error/30 text-[11px] text-error space-y-1">
          {errors.map((error, index) => <div key={index} className="flex items-start gap-1.5"><AlertTriangle size={12} className="mt-0.5 shrink-0" /> {error}</div>)}
        </div>
      )}
      <div className="p-4 bg-base-300/40">
        <div className={cx('app-discord-preview', device === 'mobile' && 'app-discord-mobile')} data-preview-theme={previewTheme}>
          {message.content && <div className="text-[13px] mb-2 whitespace-pre-wrap">{message.content}</div>}
          {message.containers.map((container, index) => (
            <div key={index} className="app-discord-container space-y-2.5 mb-2 last:mb-0" style={container.accentColor ? { borderLeftColor: container.accentColor } : undefined}>
              {container.components.map(renderComponent)}
            </div>
          ))}
          {message.containers.length === 0 && !message.content && <div className="text-xs opacity-50 text-center py-6">Brak komponentów do podglądu.</div>}
        </div>
      </div>
    </div>
  );
}

export function itemPreviewMessage(item: any): PreviewMessage {
  const rarityColor = ({ common: '#94A3B8', uncommon: '#22C55E', rare: '#3B82F6', epic: '#A855F7', legendary: '#F59E0B', mythic: '#EF4444', limited: '#EC4899' } as Record<string, string>)[item.rarity] || '#EE266F';
  const effects = Array.isArray(item.effects) ? item.effects : [];
  const effectLines = effects.length ? effects.map((effect: any) => `✨ **${effect.type}** — ${effect.value ?? 0}${effect.item ? ` • ${effect.item}${effect.quantity ? ` ×${effect.quantity}` : ''}` : ''}${effect.duration ? ` • ${Math.round(effect.duration / 60)} min` : ''}`).join('\n') : 'Brak efektów.';
  const components: PreviewComponent[] = [
    { type: 'section', text: `## ${item.emoji || '📦'} ${item.name || 'Nazwa przedmiotu'}\n${item.description || 'Opis przedmiotu pojawi się tutaj.'}`, thumbnail: item.image || undefined },
    { type: 'separator' },
    { type: 'text', content: `**Rzadkość:** ${item.rarity || 'common'} • **Typ:** ${item.item_type || item.itemType || 'custom'}\n**Cena:** ${item.base_price ?? item.basePrice ?? 0} monet • **Stack:** ${item.max_stack ?? item.maxStack ?? 1}` },
    { type: 'text', content: effectLines },
    { type: 'actionRow', components: [
      { type: 'button', label: item.usable ? 'Użyj' : 'Podgląd', style: item.usable ? 'primary' : 'secondary' },
      { type: 'button', label: 'Wystaw', style: 'secondary', disabled: !item.auctionable },
    ] },
  ];
  return { containers: [{ accentColor: rarityColor, components }] };
}
