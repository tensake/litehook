import { For, Show } from 'solid-js';
import { parseCommaList } from '../api';
import { ChevronRightIcon, PlatformIcon, PlusIcon } from '../components/Icons';
import { PageHeader } from '../components/PageHeader';
import { LISTENER_KINDS, type Listener } from '../types';

interface ListenersPageProps {
  listeners: Listener[];
  loading: boolean;
  onSelect: (id: string) => void;
  onAdd: () => void;
  onToggle: (id: string, enabled: boolean) => Promise<void> | void;
}

function summarizeListener(listener: Listener): string {
  const raw = listener.raw ?? {};
  if (listener.kind === 'telegram_scraper') {
    return typeof raw.channel_url === 'string' && raw.channel_url
      ? raw.channel_url
      : 'Public channel scraper';
  }

  const chats = parseCommaList(raw.channel_ids);
  const users = parseCommaList(raw.watch_user_ids);
  const parts: string[] = [];
  if (chats.length > 0) parts.push(`${chats.length} chat${chats.length === 1 ? '' : 's'}`);
  if (users.length > 0) parts.push(`${users.length} user${users.length === 1 ? '' : 's'}`);
  return parts.length > 0 ? parts.join(' · ') : 'No targets configured';
}

function kindLabel(kind: Listener['kind']): string {
  return LISTENER_KINDS.find((k) => k.kind === kind)?.label ?? kind;
}

export function ListenersPage(props: ListenersPageProps) {
  return (
    <section aria-label="Listeners">
      <PageHeader
        title="Listeners"
        action={
          <button type="button" class="btn btn-primary" onClick={() => props.onAdd()}>
            <PlusIcon />
            <span>New listener</span>
          </button>
        }
      />

      <Show when={!props.loading} fallback={<div class="empty-state">Loading listeners…</div>}>
        <Show
          when={props.listeners.length > 0}
          fallback={
            <div class="empty-state">
              <p>No listeners configured yet.</p>
              <button type="button" class="btn btn-primary" onClick={() => props.onAdd()}>
                <PlusIcon />
                <span>New listener</span>
              </button>
            </div>
          }
        >
          <div class="item-list">
            <For each={props.listeners}>
              {(listener) => (
                <div class={`list-row-split${listener.enabled ? '' : ' is-disabled'}`}>
                  <button
                    type="button"
                    class="list-row-link"
                    onClick={() => props.onSelect(listener.id)}
                  >
                    <span class="row-main">
                      <span class="row-title title-with-icon">
                        <PlatformIcon platform={listener.kind} size={15} />
                        <span>{listener.id}</span>
                      </span>
                      <span class="row-sub">{summarizeListener(listener)}</span>
                    </span>
                    <span class="row-meta">
                      <span>{kindLabel(listener.kind)}</span>
                      <ChevronRightIcon />
                    </span>
                  </button>

                  <div class="list-row-actions">
                    <label class="switch-label">
                      <span class="visually-hidden">
                        {listener.enabled ? `Disable ${listener.id}` : `Enable ${listener.id}`}
                      </span>
                      <input
                        type="checkbox"
                        role="switch"
                        class="listener-switch"
                        checked={listener.enabled}
                        {...({ switch: '' } as Record<string, unknown>)}
                        onChange={(e) => props.onToggle(listener.id, e.currentTarget.checked)}
                      />
                    </label>
                  </div>
                </div>
              )}
            </For>
          </div>
        </Show>
      </Show>
    </section>
  );
}
