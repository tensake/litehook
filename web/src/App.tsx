import { createEffect, createMemo, createSignal, Match, Show, Switch } from 'solid-js';
import { fetchHealth, listAccounts, listListeners, removeAccount, setListenerEnabled } from './api';
import { AddAccountModal } from './components/AddAccountModal';
import { AccountsPage } from './pages/AccountsPage';
import { HistoryPage } from './pages/HistoryPage';
import { ListenerEditorPage } from './pages/ListenerEditorPage';
import { ListenersPage } from './pages/ListenersPage';
import type { Account, HealthStatus, Listener, Route } from './types';

function parseHash(): Route {
  const hash = window.location.hash.replace(/^#/, '') || '/listeners';
  if (hash === '/accounts') return { page: 'accounts' };
  if (hash === '/history') return { page: 'history' };
  if (hash === '/listeners/new') return { page: 'listener-new' };
  const editMatch = hash.match(/^\/listeners\/(.+)$/);
  if (editMatch) return { page: 'listener-edit', id: decodeURIComponent(editMatch[1]) };
  return { page: 'listeners' };
}

function navigate(path: string) {
  if (window.location.hash !== `#${path}`) {
    window.location.hash = path;
  }
}

export function App() {
  const [route, setRoute] = createSignal<Route>(parseHash());
  const [listeners, setListeners] = createSignal<Listener[]>([]);
  const [accounts, setAccounts] = createSignal<Account[]>([]);
  const [health, setHealth] = createSignal<HealthStatus | null>(null);
  const [loading, setLoading] = createSignal(true);
  const [serverError, setServerError] = createSignal<string | null>(null);
  const [addAccountOpen, setAddAccountOpen] = createSignal(false);

  const refreshData = async () => {
    try {
      const [nextListeners, nextAccounts, nextHealth] = await Promise.all([
        listListeners(),
        listAccounts(),
        fetchHealth(),
      ]);
      setListeners(nextListeners);
      setAccounts(nextAccounts);
      setHealth(nextHealth);
      setServerError(null);
    } catch (err) {
      setServerError(err instanceof Error ? err.message : 'Failed to connect to Litehook server.');
    } finally {
      setLoading(false);
    }
  };

  createEffect(
    () => undefined,
    () => {
      const onHashChange = () => setRoute(parseHash());
      window.addEventListener('hashchange', onHashChange);
      void refreshData();
      return () => window.removeEventListener('hashchange', onHashChange);
    },
  );

  const activeListener = createMemo(() => {
    const r = route();
    if (r.page !== 'listener-edit') return null;
    return listeners().find((l) => l.id === r.id) ?? null;
  });

  const isListenersTab = () => {
    const page = route().page;
    return page === 'listeners' || page === 'listener-new' || page === 'listener-edit';
  };

  const handleAccountAdded = (account: Account) => {
    setAccounts((prev) => [...prev.filter((a) => a.id !== account.id), account]);
  };

  const handleAccountDeleted = async (id: string) => {
    await removeAccount(id);
    await refreshData();
  };

  const handleToggleListener = async (id: string, enabled: boolean) => {
    setListeners((prev) =>
      prev.map((item) => (item.id === id ? { ...item, enabled, active: enabled } : item)),
    );
    try {
      await setListenerEnabled(id, enabled);
      await refreshData();
    } catch (err) {
      setServerError(err instanceof Error ? err.message : 'Failed to update listener state.');
      await refreshData();
    }
  };

  return (
    <div class="app-shell">
      <header class="topbar">
        <a href="#/listeners" class="brand">
          <span>Litehook</span>
          <Show when={health()}>
            {(h) => <span class="brand-meta">{h().sources} running</span>}
          </Show>
        </a>

        <nav class="topbar-nav" aria-label="Primary">
          <a
            href="#/listeners"
            class="nav-tab"
            aria-current={isListenersTab() ? 'page' : undefined}
          >
            Listeners
          </a>
          <a
            href="#/accounts"
            class="nav-tab"
            aria-current={route().page === 'accounts' ? 'page' : undefined}
          >
            Accounts
          </a>
          <a
            href="#/history"
            class="nav-tab"
            aria-current={route().page === 'history' ? 'page' : undefined}
          >
            History
          </a>
        </nav>
      </header>

      <main class="main-content">
        <Show when={serverError()}>
          {(msg) => <div class="inline-error server-banner">{msg()}</div>}
        </Show>

        <Switch>
          <Match when={route().page === 'listeners'}>
            <ListenersPage
              listeners={listeners()}
              loading={loading()}
              onSelect={(id) => navigate(`/listeners/${encodeURIComponent(id)}`)}
              onAdd={() => navigate('/listeners/new')}
              onToggle={handleToggleListener}
            />
          </Match>

          <Match when={route().page === 'listener-new'}>
            <ListenerEditorPage
              listener={null}
              accounts={accounts()}
              onBack={() => navigate('/listeners')}
              onSaved={async () => {
                await refreshData();
                navigate('/listeners');
              }}
              onDeleted={() => navigate('/listeners')}
              onRequestAddAccount={() => setAddAccountOpen(true)}
            />
          </Match>

          <Match when={route().page === 'listener-edit'}>
            <Show
              when={activeListener()}
              keyed
              fallback={
                <div class="empty-state">
                  <p>{loading() ? 'Loading listener…' : 'Listener not found.'}</p>
                  <button type="button" class="btn" onClick={() => navigate('/listeners')}>
                    Back to listeners
                  </button>
                </div>
              }
            >
              {(listener) => (
                <ListenerEditorPage
                  listener={listener}
                  accounts={accounts()}
                  onBack={() => navigate('/listeners')}
                  onSaved={async () => {
                    await refreshData();
                    navigate('/listeners');
                  }}
                  onDeleted={async () => {
                    await refreshData();
                    navigate('/listeners');
                  }}
                  onRequestAddAccount={() => setAddAccountOpen(true)}
                />
              )}
            </Show>
          </Match>

          <Match when={route().page === 'accounts'}>
            <AccountsPage
              accounts={accounts()}
              loading={loading()}
              onAdd={() => setAddAccountOpen(true)}
              onDelete={handleAccountDeleted}
            />
          </Match>

          <Match when={route().page === 'history'}>
            <HistoryPage listeners={listeners()} />
          </Match>
        </Switch>
      </main>

      <AddAccountModal
        open={addAccountOpen()}
        onClose={() => setAddAccountOpen(false)}
        onAdded={handleAccountAdded}
      />
    </div>
  );
}
