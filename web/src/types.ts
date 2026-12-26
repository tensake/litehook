export type ListenerKind = 'telegram_client' | 'telegram_scraper';

export interface Listener {
  id: string;
  kind: ListenerKind;
  enabled: boolean;
  active: boolean;
  raw: Record<string, unknown>;
}

export interface ListenerPayload {
  id: string;
  kind: ListenerKind;
  enabled?: boolean;
  raw: Record<string, unknown>;
}

export type AccountPlatform = 'telegram';

export interface Account {
  id: string;
  platform: AccountPlatform;
  label: string;
  phone_number: string;
  api_id: number;
  created_at: string;
}

export interface NewAccountCredentials {
  platform: AccountPlatform;
  label: string;
  phone_number: string;
  api_id: number;
  api_hash: string;
}

export interface AuthStepResponse {
  session_id: string;
  state: 'code' | 'password' | 'ready';
  account?: Account;
}

export interface HealthStatus {
  ok: boolean;
  sources: number;
}

export type Route =
  | { page: 'listeners' }
  | { page: 'listener-new' }
  | { page: 'listener-edit'; id: string }
  | { page: 'accounts' };

export const TELEGRAM_EVENTS = [
  'messages',
  'edits',
  'deletes',
  'status',
  'profile',
  'actions',
  'chat',
] as const;

export const LISTENER_KINDS: ReadonlyArray<{ kind: ListenerKind; label: string }> = [
  { kind: 'telegram_client', label: 'Telegram Client' },
  { kind: 'telegram_scraper', label: 'Telegram Scraper' },
];

export const ACCOUNT_PLATFORMS: ReadonlyArray<{
  id: AccountPlatform;
  name: string;
  description: string;
}> = [
  {
    id: 'telegram',
    name: 'Telegram',
    description: 'User account via TDLib',
  },
];
