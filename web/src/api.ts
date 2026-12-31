import type {
  Account,
  AuthStepResponse,
  HealthStatus,
  HistoryQuery,
  Listener,
  ListenerPayload,
  NewAccountCredentials,
  WebhookRun,
} from './types';

async function readErrorMessage(res: Response): Promise<string> {
  try {
    const body = (await res.json()) as { error?: string };
    if (body?.error) return body.error;
  } catch {
    // Non-JSON error response
  }
  return `Request failed (HTTP ${res.status})`;
}

async function fetchJson<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, init);
  if (!res.ok) {
    throw new Error(await readErrorMessage(res));
  }
  return (await res.json()) as T;
}

async function sendJson(url: string, method: string, body?: unknown): Promise<void> {
  const res = await fetch(url, {
    method,
    headers: body !== undefined ? { 'Content-Type': 'application/json' } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    throw new Error(await readErrorMessage(res));
  }
}

export function fetchHealth(): Promise<HealthStatus> {
  return fetchJson<HealthStatus>('/health');
}

export function listListeners(): Promise<Listener[]> {
  return fetchJson<Listener[]>('/sources');
}

export function saveListener(payload: ListenerPayload, isNew: boolean): Promise<void> {
  const url = isNew ? '/sources' : `/sources/${encodeURIComponent(payload.id)}`;
  return sendJson(url, isNew ? 'POST' : 'PUT', payload);
}

export function deleteListener(id: string): Promise<void> {
  return sendJson(`/sources/${encodeURIComponent(id)}`, 'DELETE');
}

export function setListenerEnabled(id: string, enabled: boolean): Promise<void> {
  return sendJson(`/sources/${encodeURIComponent(id)}/enabled`, 'PUT', { enabled });
}

export function listAccounts(): Promise<Account[]> {
  return fetchJson<Account[]>('/accounts');
}

export function removeAccount(id: string): Promise<void> {
  return sendJson(`/accounts/${encodeURIComponent(id)}`, 'DELETE');
}

export function startAccountAuth(creds: NewAccountCredentials): Promise<AuthStepResponse> {
  return fetchJson<AuthStepResponse>('/accounts/auth/start', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(creds),
  });
}

export function submitAccountCode(sessionId: string, code: string): Promise<AuthStepResponse> {
  return fetchJson<AuthStepResponse>(
    `/accounts/auth/${encodeURIComponent(sessionId)}/code`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ code }),
    },
  );
}

export function submitAccountPassword(
  sessionId: string,
  password: string,
): Promise<AuthStepResponse> {
  return fetchJson<AuthStepResponse>(
    `/accounts/auth/${encodeURIComponent(sessionId)}/password`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ password }),
    },
  );
}

export async function cancelAccountAuth(sessionId: string): Promise<void> {
  try {
    await fetch(`/accounts/auth/${encodeURIComponent(sessionId)}`, { method: 'DELETE' });
  } catch {
    // Best-effort cleanup on dialog close
  }
}

export function listHistory(query: HistoryQuery = {}): Promise<WebhookRun[]> {
  const params = new URLSearchParams();
  if (query.source_id) params.set('source_id', query.source_id);
  if (query.event) params.set('event', query.event);
  if (query.success !== undefined) params.set('success', String(query.success));
  if (query.limit !== undefined) params.set('limit', String(query.limit));
  if (query.offset !== undefined) params.set('offset', String(query.offset));
  const qs = params.toString();
  return fetchJson<WebhookRun[]>(qs ? `/history?${qs}` : '/history');
}

export function replayWebhookRun(id: string): Promise<WebhookRun> {
  return fetchJson<WebhookRun>(`/history/${encodeURIComponent(id)}/replay`, {
    method: 'POST',
  });
}

export function clearHistory(olderThanDays?: number): Promise<{ deleted: number }> {
  const qs = olderThanDays !== undefined ? `?older_than_days=${olderThanDays}` : '';
  return fetchJson<{ deleted: number }>(`/history${qs}`, { method: 'DELETE' });
}

export function parseCommaList(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value.map((item) => String(item).trim()).filter(Boolean);
  }
  if (typeof value === 'string') {
    return value
      .split(',')
      .map((item) => item.trim())
      .filter(Boolean);
  }
  return [];
}

export function toCommaString(items: string[]): string {
  return items.join(', ');
}
