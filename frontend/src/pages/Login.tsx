import React, { useEffect, useState } from 'react';
import { AlertTriangle, KeyRound, Loader2, Lock, ShieldCheck } from 'lucide-react';
import { apiJson, ApiError, setCsrfToken } from '../lib/api';
import { useApp } from '../lib/store';

export function LoginPage() {
  const { refreshAuth } = useApp();
  const [methods, setMethods] = useState<{ mode?: string; password?: boolean; oauth?: boolean }>({});
  const [password, setPassword] = useState('');
  const [remember, setRemember] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const params = new URLSearchParams(location.search);

  useEffect(() => {
    apiJson.get('/api/v1/auth/methods').then(setMethods).catch(() => {});
    if (params.get('login') === 'error') setError('Logowanie przez Discord nie powiodło się lub zostało anulowane.');
  }, []);

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!password.trim()) { setError('Podaj hasło panelu.'); return; }
    setBusy(true); setError('');
    try {
      const response = await apiJson.post<any>('/api/v1/auth/login', { password, remember });
      if (response?.csrf || response?.csrfToken) setCsrfToken(response.csrf || response.csrfToken);
      await refreshAuth();
    } catch (err) {
      setError(err instanceof ApiError ? err.message : 'Nie udało się zalogować.');
    } finally { setBusy(false); }
  };

  return (
    <div className="min-h-screen flex items-center justify-center p-6 bg-base-100">
      <div className="w-full max-w-md">
        <div className="flex items-center gap-3 mb-5 justify-center">
          <img src="/brand/astodash-icon-128.png?v=2" alt="" className="w-11 h-11 rounded-xl" onError={event => { (event.target as HTMLImageElement).style.display = 'none'; }} />
          <div>
            <div className="font-semibold text-lg leading-tight">Pookie-chan</div>
            <div className="text-xs text-base-content/50">Control Center 3.0</div>
          </div>
        </div>
        <div className="panel p-6">
          <h1 className="font-semibold text-lg">Logowanie do panelu</h1>
          <p className="text-xs text-base-content/55 mt-1">Dostęp wyłącznie dla uprawnionych członków prywatnego serwera Pookie-chan.</p>
          {error && <div className="alert alert-error text-xs py-2 mt-4"><AlertTriangle size={15} /><span>{error}</span></div>}
          {methods.oauth !== false && (
            <a className="btn btn-primary w-full mt-5 gap-2" href="/api/v1/auth/login">
              <ShieldCheck size={16} /> Zaloguj przez Discord
            </a>
          )}
          {methods.password && (
            <>
              {methods.oauth !== false && <div className="divider my-4 text-[10px] text-base-content/40">lub hasło panelu</div>}
              <form onSubmit={submit} className="space-y-3">
                <label className="form-control w-full">
                  <span className="label-text text-xs mb-1">Hasło panelu</span>
                  <div className="input input-bordered flex items-center gap-2">
                    <KeyRound size={15} className="text-base-content/45" />
                    <input type="password" value={password} onChange={event => setPassword(event.target.value)} className="grow bg-transparent outline-none" placeholder="••••••••" autoFocus autoComplete="current-password" />
                  </div>
                </label>
                <label className="flex items-center gap-2 text-xs text-base-content/65 cursor-pointer">
                  <input type="checkbox" className="checkbox checkbox-xs" checked={remember} onChange={event => setRemember(event.target.checked)} /> Zapamiętaj sesję na tym urządzeniu
                </label>
                <button type="submit" className="btn btn-primary w-full" disabled={busy}>
                  {busy ? <Loader2 size={15} className="animate-spin" /> : <Lock size={15} />} Zaloguj
                </button>
              </form>
            </>
          )}
          {methods.oauth === false && !methods.password && (
            <div className="alert alert-warning text-xs mt-4"><AlertTriangle size={15} /><span>Logowanie nie jest skonfigurowane. Ustaw OAuth2 lub hasło w konfiguracji panelu.</span></div>
          )}
        </div>
        <div className="text-center text-[11px] text-base-content/40 mt-4">Sesja jest chroniona cookie HttpOnly, CSRF i limitem prób logowania.</div>
      </div>
    </div>
  );
}
