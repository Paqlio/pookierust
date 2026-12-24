import { useCallback, useEffect, useRef, useState } from 'react';

let csrfToken = '';
export function setCsrfToken(token: string) { csrfToken = token || ''; }
export function getCsrfToken() { return csrfToken; }

export class ApiError extends Error {
  status: number;
  code: string;
  fields?: Record<string, string>;
  constructor(status: number, code: string, message: string, fields?: Record<string, string>) {
    super(message);
    this.status = status;
    this.code = code;
    this.fields = fields;
  }
}

export async function api<T = any>(path: string, init: RequestInit = {}): Promise<T> {
  const method = (init.method || 'GET').toUpperCase();
  const headers = new Headers(init.headers || {});
  if (init.body && !(init.body instanceof FormData) && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json');
  }
  if (!['GET', 'HEAD', 'OPTIONS'].includes(method) && csrfToken) {
    headers.set('X-CSRF-Token', csrfToken);
  }
  let response: Response;
  try {
    response = await fetch(path, { credentials: 'same-origin', ...init, headers });
  } catch (error) {
    if ((error as any)?.name === 'AbortError') throw error;
    throw new ApiError(0, 'network_error', 'Brak połączenia z serwerem. Sprawdź host lub połączenie sieciowe.');
  }
  const text = await response.text();
  let payload: any = null;
  try { payload = text ? JSON.parse(text) : null; } catch { payload = null; }
  if (!response.ok) {
    const err = payload?.error;
    if (response.status === 401) window.dispatchEvent(new CustomEvent('pookie:unauthorized'));
    throw new ApiError(response.status, err?.code || `http_${response.status}`, err?.message || `HTTP ${response.status}`, err?.fields);
  }
  return payload as T;
}

export async function apiBlob(path: string, init: RequestInit = {}): Promise<Blob> {
  const method = (init.method || 'GET').toUpperCase();
  const headers = new Headers(init.headers || {});
  if (init.body && !(init.body instanceof FormData) && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json');
  }
  if (!['GET', 'HEAD', 'OPTIONS'].includes(method) && csrfToken) {
    headers.set('X-CSRF-Token', csrfToken);
  }
  let response: Response;
  try {
    response = await fetch(path, { credentials: 'same-origin', ...init, headers });
  } catch (error) {
    if ((error as any)?.name === 'AbortError') throw error;
    throw new ApiError(0, 'network_error', 'Brak połączenia z serwerem. Sprawdź host lub połączenie sieciowe.');
  }
  if (!response.ok) {
    const text = await response.text();
    let payload: any = null;
    try { payload = text ? JSON.parse(text) : null; } catch { payload = null; }
    const err = payload?.error;
    if (response.status === 401) window.dispatchEvent(new CustomEvent('pookie:unauthorized'));
    throw new ApiError(response.status, err?.code || `http_${response.status}`, err?.message || `HTTP ${response.status}`, err?.fields);
  }
  return response.blob();
}

export const apiJson = {
  get: <T = any>(path: string, signal?: AbortSignal) => api<T>(path, { signal }),
  post: <T = any>(path: string, body?: any) => api<T>(path, { method: 'POST', body: body === undefined ? undefined : JSON.stringify(body) }),
  patch: <T = any>(path: string, body?: any) => api<T>(path, { method: 'PATCH', body: body === undefined ? undefined : JSON.stringify(body) }),
  put: <T = any>(path: string, body?: any) => api<T>(path, { method: 'PUT', body: body === undefined ? undefined : JSON.stringify(body) }),
  delete: <T = any>(path: string) => api<T>(path, { method: 'DELETE' }),
};

type Listener = (path: string) => void;
const invalidationListeners = new Set<Listener>();

export function notifyMutation(path: string) {
  invalidationListeners.forEach(listener => {
    try { listener(path); } catch { /* ignore */ }
  });
}

export function subscribeInvalidation(listener: Listener) {
  invalidationListeners.add(listener);
  return () => { invalidationListeners.delete(listener); };
}

export interface ApiState<T> {
  data: T | null;
  error: ApiError | null;
  loading: boolean;
  refreshing: boolean;
  reload: () => void;
  setData: (updater: T | ((prev: T | null) => T | null)) => void;
}

export function useApi<T = any>(path: string | null, options: { enabled?: boolean; live?: boolean; refreshMs?: number } = {}): ApiState<T> {
  const { enabled = true, live = true, refreshMs } = options;
  const [data, setDataState] = useState<T | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const [loading, setLoading] = useState<boolean>(Boolean(path && enabled));
  const [refreshing, setRefreshing] = useState(false);
  const [nonce, setNonce] = useState(0);
  const dataRef = useRef<T | null>(null);
  const pathRef = useRef(path);
  pathRef.current = path;

  const setData = useCallback((updater: T | ((prev: T | null) => T | null)) => {
    setDataState(prev => {
      const next = typeof updater === 'function' ? (updater as (value: T | null) => T | null)(prev) : updater;
      dataRef.current = next;
      return next;
    });
  }, []);

  const reload = useCallback(() => setNonce(value => value + 1), []);

  useEffect(() => {
    if (!path || !enabled) {
      setLoading(false);
      setError(null);
      return;
    }
    const controller = new AbortController();
    let active = true;
    setError(null);
    if (dataRef.current === null) setLoading(true); else setRefreshing(true);
    apiJson.get<T>(path, controller.signal)
      .then(payload => {
        if (!active) return;
        dataRef.current = payload;
        setDataState(payload);
      })
      .catch(err => {
        if (!active || err?.name === 'AbortError') return;
        setError(err instanceof ApiError ? err : new ApiError(0, 'unknown', String(err)));
      })
      .finally(() => {
        if (!active) return;
        setLoading(false);
        setRefreshing(false);
      });
    return () => { active = false; controller.abort(); };
  }, [path, enabled, nonce]);

  useEffect(() => {
    if (!path || !enabled || !live) return;
    const current = path.replace(/^\/api\/v1/, '');
    return subscribeInvalidation(changed => {
      const normalized = changed.replace(/^\/api\/v1/, '');
      if (current === normalized || current.startsWith(normalized) || normalized.startsWith(current)) {
        setNonce(value => value + 1);
      }
    });
  }, [path, enabled, live]);

  useEffect(() => {
    if (!refreshMs || !path || !enabled || !live) return;
    const timer = window.setInterval(() => setNonce(value => value + 1), refreshMs);
    return () => window.clearInterval(timer);
  }, [refreshMs, path, enabled, live]);

  return { data, error, loading, refreshing, reload, setData };
}

export function useDebouncedValue<T>(value: T, delay = 250): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(value), delay);
    return () => window.clearTimeout(timer);
  }, [value, delay]);
  return debounced;
}
