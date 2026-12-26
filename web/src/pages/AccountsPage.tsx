import { For, Show } from 'solid-js';
import { ConfirmDeleteButton } from '../components/ConfirmDeleteButton';
import { PlatformIcon, PlusIcon } from '../components/Icons';
import { PageHeader } from '../components/PageHeader';
import { ACCOUNT_PLATFORMS, type Account } from '../types';

interface AccountsPageProps {
  accounts: Account[];
  loading: boolean;
  onAdd: () => void;
  onDelete: (id: string) => Promise<void> | void;
}

function platformName(id: Account['platform']): string {
  return ACCOUNT_PLATFORMS.find((p) => p.id === id)?.name ?? id;
}

export function AccountsPage(props: AccountsPageProps) {
  return (
    <section aria-label="Accounts">
      <PageHeader
        title="Accounts"
        action={
          <button type="button" class="btn btn-primary" onClick={() => props.onAdd()}>
            <PlusIcon />
            <span>New account</span>
          </button>
        }
      />

      <Show when={!props.loading} fallback={<div class="empty-state">Loading accounts…</div>}>
        <Show
          when={props.accounts.length > 0}
          fallback={
            <div class="empty-state">
              <p>No accounts connected yet.</p>
              <button type="button" class="btn btn-primary" onClick={() => props.onAdd()}>
                <PlusIcon />
                <span>New account</span>
              </button>
            </div>
          }
        >
          <div class="item-list">
            <For each={props.accounts}>
              {(account) => (
                <div class="list-row">
                  <span class="row-main">
                    <span class="row-title title-with-icon">
                      <PlatformIcon platform={account.platform} size={15} />
                      <span>{account.label}</span>
                    </span>
                    <span class="row-sub">
                      {platformName(account.platform)} · {account.phone_number}
                    </span>
                  </span>
                  <span class="row-meta">
                    <ConfirmDeleteButton
                      iconOnly
                      label={`Delete ${account.label}`}
                      onConfirm={() => props.onDelete(account.id)}
                    />
                  </span>
                </div>
              )}
            </For>
          </div>
        </Show>
      </Show>
    </section>
  );
}
