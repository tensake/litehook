import { createEffect, createSignal, createUniqueId, For, Show } from 'solid-js';
import { deleteListener, parseCommaList, saveListener, toCommaString } from '../api';
import { ConfirmDeleteButton } from '../components/ConfirmDeleteButton';
import { PlatformIcon, PlusIcon } from '../components/Icons';
import { PageHeader } from '../components/PageHeader';
import { TagInput } from '../components/TagInput';
import { attachFormValidation } from '../lib/validation';
import {
  LISTENER_KINDS,
  TELEGRAM_EVENTS,
  type Account,
  type Listener,
  type ListenerKind,
} from '../types';

interface ListenerEditorPageProps {
  listener: Listener | null;
  accounts: Account[];
  onBack: () => void;
  onSaved: () => Promise<void> | void;
  onDeleted: () => Promise<void> | void;
  onRequestAddAccount: () => void;
}

function matchAccount(raw: Record<string, unknown>, accounts: Account[]): string {
  if (typeof raw.account_id === 'string' && accounts.some((a) => a.id === raw.account_id)) {
    return raw.account_id;
  }
  return accounts[0]?.id ?? '';
}

export function ListenerEditorPage(props: ListenerEditorPageProps) {
  const uid = createUniqueId();
  const isNew = () => props.listener === null;
  let formRef: HTMLFormElement | undefined;

  const initialRaw = () => props.listener?.raw ?? {};

  const [name, setName] = createSignal(props.listener?.id ?? '');
  const [kind, setKind] = createSignal<ListenerKind>(props.listener?.kind ?? 'telegram_client');
  const [webhookUrl, setWebhookUrl] = createSignal(String(initialRaw().webhook_url ?? ''));
  const [accountId, setAccountId] = createSignal(matchAccount(initialRaw(), props.accounts));
  const [channels, setChannels] = createSignal<string[]>(parseCommaList(initialRaw().channel_ids));
  const [watchUsers, setWatchUsers] = createSignal<string[]>(
    parseCommaList(initialRaw().watch_user_ids),
  );
  const [watchEvents, setWatchEvents] = createSignal<string[]>(
    parseCommaList(initialRaw().watch_events),
  );
  const [channelUrl, setChannelUrl] = createSignal(String(initialRaw().channel_url ?? ''));
  const [pollInterval, setPollInterval] = createSignal(
    String(initialRaw().poll_interval ?? 300),
  );
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  createEffect(
    () => props.accounts,
    (list) => {
      if (!accountId() && list.length > 0) {
        setAccountId(list[0].id);
      }
    },
  );

  createEffect(
    () => formRef,
    (form) => {
      if (!form) return;
      return attachFormValidation(form);
    },
  );

  const handleSubmit = async (e: SubmitEvent) => {
    e.preventDefault();
    setError(null);

    const trimmedName = name().trim();
    const trimmedWebhook = webhookUrl().trim();
    if (!trimmedName) {
      setError('Listener name is required.');
      return;
    }
    if (!trimmedWebhook) {
      setError('Webhook URL is required.');
      return;
    }

    let raw: Record<string, unknown>;
    if (kind() === 'telegram_client') {
      const account = props.accounts.find((a) => a.id === accountId());
      if (!account) {
        setError('Select a logged-in account first, or add one in the Accounts tab.');
        return;
      }

      raw = {
        id: trimmedName,
        account_id: account.id,
        webhook_url: trimmedWebhook,
        channel_ids: toCommaString(channels()),
        watch_user_ids: toCommaString(watchUsers()),
        watch_events: toCommaString(watchEvents()),
      };
    } else {
      const interval = Number(pollInterval());
      if (!channelUrl().trim()) {
        setError('Channel URL is required.');
        return;
      }
      if (!Number.isInteger(interval) || interval < 1) {
        setError('Poll interval must be at least 1 second.');
        return;
      }
      raw = {
        id: trimmedName,
        channel_url: channelUrl().trim(),
        poll_interval: interval,
        webhook_url: trimmedWebhook,
      };
    }

    setSaving(true);
    try {
      await saveListener(
        { id: trimmedName, kind: kind(), enabled: props.listener?.enabled ?? true, raw },
        isNew(),
      );
      await props.onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to save listener.');
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async () => {
    if (!props.listener) return;
    setError(null);
    try {
      await deleteListener(props.listener.id);
      await props.onDeleted();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to delete listener.');
    }
  };

  return (
    <section aria-label={isNew() ? 'New listener' : `Edit ${props.listener?.id}`}>
      <PageHeader
        title={isNew() ? 'New listener' : props.listener!.id}
        onBack={props.onBack}
        backLabel="Back to listeners"
      />

      <form ref={formRef} class="editor-form" onSubmit={handleSubmit}>
        <Show when={error()}>{(msg) => <div class="inline-error">{msg()}</div>}</Show>

        <section class="editor-section" aria-label="General settings">
          <h2 class="section-title">General</h2>

          <div class="field-row">
            <div class="field">
              <label class="field-label" for={`${uid}-name`}>
                Name
              </label>
              <input
                id={`${uid}-name`}
                class="input"
                type="text"
                required
                disabled={!isNew()}
                placeholder="e.g. news_watcher"
                data-error={`${uid}-name-err`}
                value={name()}
                onInput={(e) => setName(e.currentTarget.value)}
              />
              <span id={`${uid}-name-err`} class="field-error">
                Enter a unique name for this listener.
              </span>
            </div>

            <div class="field">
              <label class="field-label" for={`${uid}-kind`}>
                Source type
              </label>
              <select
                id={`${uid}-kind`}
                class="select"
                disabled={!isNew()}
                value={kind()}
                onChange={(e) => setKind(e.currentTarget.value as ListenerKind)}
              >
                <For each={LISTENER_KINDS}>
                  {(item) => <option value={item.kind}>{item.label}</option>}
                </For>
              </select>
            </div>
          </div>

          <div class="field">
            <label class="field-label" for={`${uid}-webhook`}>
              Webhook URL
            </label>
            <span id={`${uid}-webhook-hint`} class="field-hint">
              Endpoint that will receive webhook POST requests.
            </span>
            <input
              id={`${uid}-webhook`}
              class="input"
              type="url"
              required
              placeholder="https://example.com/webhook"
              aria-describedby={`${uid}-webhook-hint`}
              data-error={`${uid}-webhook-err`}
              value={webhookUrl()}
              onInput={(e) => setWebhookUrl(e.currentTarget.value)}
            />
            <span id={`${uid}-webhook-err`} class="field-error">
              Enter a valid http:// or https:// URL.
            </span>
          </div>

          <Show when={kind() === 'telegram_client'}>
            <div class="field">
              <label class="field-label title-with-icon" for={`${uid}-account`}>
                <PlatformIcon platform="telegram" size={14} />
                <span>Account</span>
              </label>
              <span id={`${uid}-account-hint`} class="field-hint">
                Listen to events using a Telegram account. You can configure one in Accounts tab.
              </span>
              <Show
                when={props.accounts.length > 0}
                fallback={
                  <div>
                    <button
                      type="button"
                      class="btn"
                      onClick={() => props.onRequestAddAccount()}
                    >
                      <PlatformIcon platform="telegram" size={15} />
                      <span>Add a Telegram account first</span>
                    </button>
                  </div>
                }
              >
                <div class="inline-field-action">
                  <select
                    id={`${uid}-account`}
                    class="select"
                    required
                    aria-describedby={`${uid}-account-hint`}
                    value={accountId()}
                    onChange={(e) => setAccountId(e.currentTarget.value)}
                  >
                    <For each={props.accounts}>
                      {(acc) => (
                        <option value={acc.id}>
                          {acc.label} ({acc.phone_number})
                        </option>
                      )}
                    </For>
                  </select>
                  <button
                    type="button"
                    class="btn"
                    onClick={() => props.onRequestAddAccount()}
                  >
                    <PlusIcon />
                    <span>Add</span>
                  </button>
                </div>
              </Show>
            </div>
          </Show>
        </section>

        <hr class="section-divider" />

        <Show
          when={kind() === 'telegram_client'}
          fallback={
            <section class="editor-section" aria-label="Channel settings">
              <h2 class="section-title">Channel & polling</h2>

              <div class="field-row">
                <div class="field">
                  <label class="field-label" for={`${uid}-channel-url`}>
                    Channel URL
                  </label>
                  <span id={`${uid}-channel-url-hint`} class="field-hint">
                    Public Telegram web preview URL (https://t.me/s/channel).
                  </span>
                  <input
                    id={`${uid}-channel-url`}
                    class="input"
                    type="url"
                    required
                    placeholder="https://t.me/s/telegram"
                    aria-describedby={`${uid}-channel-url-hint`}
                    data-error={`${uid}-channel-url-err`}
                    value={channelUrl()}
                    onInput={(e) => setChannelUrl(e.currentTarget.value)}
                  />
                  <span id={`${uid}-channel-url-err`} class="field-error">
                    Enter a valid channel URL.
                  </span>
                </div>

                <div class="field">
                  <label class="field-label" for={`${uid}-interval`}>
                    Poll interval (seconds)
                  </label>
                  <span id={`${uid}-interval-hint`} class="field-hint">
                    How often to check for new posts.
                  </span>
                  <input
                    id={`${uid}-interval`}
                    class="input"
                    type="number"
                    required
                    min={1}
                    aria-describedby={`${uid}-interval-hint`}
                    data-error={`${uid}-interval-err`}
                    value={pollInterval()}
                    onInput={(e) => setPollInterval(e.currentTarget.value)}
                  />
                  <span id={`${uid}-interval-err`} class="field-error">
                    Enter a number that is greater than 0.
                  </span>
                </div>
              </div>
            </section>
          }
        >
          <section class="editor-section" aria-label="Listening targets">
            <h2 class="section-title">What to listen for</h2>

            <TagInput
              label="Channels & groups"
              hint={
                <>
                  Enter a username, @handle, t.me link, or numeric chat ID. Press <kbd>TAB</kbd> to
                  add.
                </>
              }
              placeholder="telegram, -1001234567890"
              values={channels()}
              onChange={setChannels}
            />

            <TagInput
              label="Watched users"
              hint={
                <>
                  Enter user IDs or @usernames to monitor status, profile changes, and messages.
                  Press <kbd>TAB</kbd> to add.
                </>
              }
              placeholder="@username, 123456789"
              values={watchUsers()}
              onChange={setWatchUsers}
            />

            <TagInput
              label="Events"
              hint={
                <>
                  Leave empty to receive all events, or pick/type specific event types. Press{' '}
                  <kbd>TAB</kbd> to add or pick from list below.
                </>
              }
              placeholder="messages, status, profile"
              values={watchEvents()}
              onChange={setWatchEvents}
              suggestions={TELEGRAM_EVENTS}
            />
          </section>
        </Show>

        <div class="editor-footer">
          <Show when={!isNew()}>
            <ConfirmDeleteButton onConfirm={handleDelete} disabled={saving()} />
          </Show>
          <div class="editor-footer-right">
            <button type="submit" class="btn btn-primary" disabled={saving()}>
              {saving() ? 'Saving…' : isNew() ? 'Create listener' : 'Save changes'}
            </button>
          </div>
        </div>
      </form>
    </section>
  );
}
