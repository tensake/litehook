import { createEffect, createMemo, createSignal, createUniqueId, For, onCleanup, Show } from 'solid-js';
import { clearHistory, listHistory, replayWebhookRun } from '../api';
import { PlatformIcon, RefreshIcon, ReplayIcon, TrashIcon } from '../components/Icons';
import { PageHeader } from '../components/PageHeader';
import type { Listener, WebhookRun } from '../types';

const CLEAR_OPTIONS: ReadonlyArray<{ key: string; label: string; days?: number; danger?: boolean }> = [
  { key: '1d', label: 'Older than 1 day', days: 1 },
  { key: '7d', label: 'Older than 7 days', days: 7 },
  { key: '14d', label: 'Older than 14 days', days: 14 },
  { key: 'all', label: 'All runs', danger: true },
];

const RELATIVE_TIME_FORMATTER = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' });
const ABSOLUTE_TIME_FORMATTER = new Intl.DateTimeFormat(undefined, {
  dateStyle: 'medium',
  timeStyle: 'medium',
});

interface HistoryPageProps {
  listeners: Listener[];
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function extractData(run: WebhookRun): Record<string, unknown> | null {
  return asRecord(asRecord(run.payload)?.data);
}

function extractMessageText(run: WebhookRun): string | null {
  const text = extractData(run)?.text;
  if (typeof text === 'string' && text.trim().length > 0) {
    return text;
  }
  return null;
}

function extractAuthor(run: WebhookRun): string | null {
  const data = extractData(run);
  const author = data?.author;
  if (typeof author === 'string' && author.trim().length > 0) return author;
  const channel = asRecord(data?.channel);
  if (typeof channel?.name === 'string' && channel.name.trim().length > 0) return channel.name;
  return null;
}

function extractMedia(run: WebhookRun): string[] {
  const media = extractData(run)?.media;
  if (!Array.isArray(media)) return [];
  return media.filter((item): item is string => typeof item === 'string' && item.trim().length > 0);
}

function safeHttpUrl(raw: string): string | null {
  try {
    const parsed = new URL(raw);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return parsed.toString();
    }
  } catch {
    // Ignore non-URL strings
  }
  return null;
}

function summarizeRun(run: WebhookRun): string {
  const text = extractMessageText(run);
  if (text) return text.replace(/\s+/g, ' ').trim();

  const data = extractData(run);
  const media = extractMedia(run);

  switch (run.event) {
    case 'message.created':
    case 'message.edited':
      if (media.length > 0) return `${media.length} media attachment${media.length === 1 ? '' : 's'}`;
      if (typeof data?.chat_id === 'string') return `Chat ${data.chat_id}`;
      return 'Empty message';
    case 'message.deleted': {
      const ids = Array.isArray(data?.message_ids) ? data.message_ids.length : 0;
      const chat = typeof data?.chat_id === 'string' ? ` in ${data.chat_id}` : '';
      return `Deleted ${ids} message${ids === 1 ? '' : 's'}${chat}`;
    }
    case 'user.status': {
      const userId = typeof data?.user_id === 'string' ? data.user_id : 'unknown';
      const status = typeof data?.status === 'string' ? data.status : 'updated';
      return `User ${userId} · ${status}`;
    }
    case 'user.profile': {
      const userId = typeof data?.user_id === 'string' ? data.user_id : 'unknown';
      const changes = asRecord(data?.changes);
      const keys = changes ? Object.keys(changes) : [];
      return keys.length > 0
        ? `User ${userId} changed ${keys.join(', ')}`
        : `User ${userId} profile updated`;
    }
    case 'chat.action': {
      const action = typeof data?.action === 'string' ? data.action : 'action';
      const chat = typeof data?.chat_id === 'string' ? ` in ${data.chat_id}` : '';
      return `${action}${chat}`;
    }
    case 'chat.title': {
      const title = typeof data?.title === 'string' ? data.title : '';
      return title ? `Title changed to “${title}”` : 'Chat title updated';
    }
    case 'chat.photo': {
      const hasPhoto = typeof data?.photo_id === 'string' && data.photo_id.length > 0;
      return hasPhoto ? 'Chat photo updated' : 'Chat photo removed';
    }
    default:
      return run.event;
  }
}

function formatRelativeTime(iso: string): string {
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return iso;
  const diffSec = Math.round((ts - Date.now()) / 1000);
  const abs = Math.abs(diffSec);
  if (abs < 60) return RELATIVE_TIME_FORMATTER.format(diffSec, 'second');
  const diffMin = Math.round(diffSec / 60);
  if (Math.abs(diffMin) < 60) return RELATIVE_TIME_FORMATTER.format(diffMin, 'minute');
  const diffHour = Math.round(diffMin / 60);
  if (Math.abs(diffHour) < 24) return RELATIVE_TIME_FORMATTER.format(diffHour, 'hour');
  const diffDay = Math.round(diffHour / 24);
  if (Math.abs(diffDay) < 30) return RELATIVE_TIME_FORMATTER.format(diffDay, 'day');
  return ABSOLUTE_TIME_FORMATTER.format(new Date(ts));
}

function formatAbsoluteTime(iso: string): string {
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return iso;
  return ABSOLUTE_TIME_FORMATTER.format(new Date(ts));
}

function statusLabel(run: WebhookRun): string {
  if (run.status_code !== null) return String(run.status_code);
  return run.success ? 'OK' : 'Failed';
}

export function HistoryPage(props: HistoryPageProps) {
  const [runs, setRuns] = createSignal<WebhookRun[]>([]);
  const [loading, setLoading] = createSignal(true);
  const [loadingMore, setLoadingMore] = createSignal(false);
  const [hasMore, setHasMore] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const [sourceFilter, setSourceFilter] = createSignal('');
  const [statusFilter, setStatusFilter] = createSignal<'all' | 'success' | 'failed'>('all');
  const [replayingIds, setReplayingIds] = createSignal<Record<string, boolean>>({});
  const [replayFeedback, setReplayFeedback] = createSignal<Record<string, 'sent' | 'failed'>>({});
  const [sentinelEl, setSentinelEl] = createSignal<HTMLDivElement | undefined>(undefined);
  const clearPanelId = createUniqueId();
  let clearPanelRef: HTMLDivElement | undefined;
  const [clearing, setClearing] = createSignal(false);
  const [armedClearKey, setArmedClearKey] = createSignal<string | null>(null);
  const [notice, setNotice] = createSignal<string | null>(null);
  let clearConfirmTimer: ReturnType<typeof setTimeout> | undefined;
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  const feedbackTimers = new Map<string, ReturnType<typeof setTimeout>>();
  let fetchSeq = 0;

  onCleanup(() => {
    for (const timer of feedbackTimers.values()) clearTimeout(timer);
    feedbackTimers.clear();
    if (clearConfirmTimer !== undefined) clearTimeout(clearConfirmTimer);
    if (noticeTimer !== undefined) clearTimeout(noticeTimer);
  });

  const resetClearConfirm = () => {
    if (clearConfirmTimer !== undefined) {
      clearTimeout(clearConfirmTimer);
      clearConfirmTimer = undefined;
    }
    setArmedClearKey(null);
  };

  const showNotice = (message: string) => {
    if (noticeTimer !== undefined) clearTimeout(noticeTimer);
    setNotice(message);
    noticeTimer = setTimeout(() => {
      setNotice(null);
      noticeTimer = undefined;
    }, 3000);
  };

  const handleClearChoice = async (option: (typeof CLEAR_OPTIONS)[number]) => {
    if (clearing()) return;

    if (armedClearKey() !== option.key) {
      setArmedClearKey(option.key);
      if (clearConfirmTimer !== undefined) clearTimeout(clearConfirmTimer);
      clearConfirmTimer = setTimeout(() => {
        setArmedClearKey(null);
        clearConfirmTimer = undefined;
      }, 3000);
      return;
    }

    resetClearConfirm();
    setClearing(true);
    setError(null);
    try {
      const { deleted } = await clearHistory(option.days);
      clearPanelRef?.hidePopover?.();
      showNotice(
        deleted === 0
          ? 'No matching runs to clear.'
          : `Cleared ${deleted} run${deleted === 1 ? '' : 's'}.`,
      );
      await fetchPage(true);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to clear webhook history.');
    } finally {
      setClearing(false);
    }
  };

  const knownSources = createMemo(() => {
    const ids = new Set<string>();
    for (const l of props.listeners) ids.add(l.id);
    for (const r of runs()) ids.add(r.source_id);
    return Array.from(ids).sort((a, b) => a.localeCompare(b));
  });

  const buildQuery = (offset: number) => ({
    source_id: sourceFilter() || undefined,
    success: statusFilter() === 'all' ? undefined : statusFilter() === 'success',
    limit: 50,
    offset,
  });

  const fetchPage = async (reset: boolean) => {
    if (!reset && (loading() || loadingMore() || !hasMore())) return;

    const seq = ++fetchSeq;
    if (reset) {
      setLoading(true);
    } else {
      setLoadingMore(true);
    }
    setError(null);

    try {
      const offset = reset ? 0 : runs().length;
      const fetched = await listHistory(buildQuery(offset));
      if (seq !== fetchSeq) return;
      setHasMore(fetched.length === 50);
      setRuns((prev) => (reset ? fetched : [...prev, ...fetched]));
    } catch (err) {
      if (seq !== fetchSeq) return;
      setError(err instanceof Error ? err.message : 'Failed to load webhook history.');
    } finally {
      if (seq === fetchSeq) {
        setLoading(false);
        setLoadingMore(false);
      }
    }
  };

  createEffect(
    () => [sourceFilter(), statusFilter()] as const,
    () => {
      void fetchPage(true);
    },
  );

  createEffect(
    () => [sentinelEl(), hasMore(), loading(), loadingMore(), error()] as const,
    ([el, more, isLoading, isLoadingMore, err]) => {
      if (!el || !more || isLoading || isLoadingMore || err) return;
      if (typeof IntersectionObserver === 'undefined') return;

      const observer = new IntersectionObserver(
        (entries) => {
          if (entries.some((entry) => entry.isIntersecting)) {
            void fetchPage(false);
          }
        },
        { rootMargin: '200px' },
      );
      observer.observe(el);
      return () => observer.disconnect();
    },
  );

  const hasActiveFilter = () => sourceFilter() !== '' || statusFilter() !== 'all';

  const matchesCurrentFilter = (run: WebhookRun) => {
    if (sourceFilter() && run.source_id !== sourceFilter()) return false;
    if (statusFilter() === 'success' && !run.success) return false;
    if (statusFilter() === 'failed' && run.success) return false;
    return true;
  };

  const handleReplay = async (run: WebhookRun) => {
    if (replayingIds()[run.id]) return;

    setError(null);
    setReplayingIds((prev) => ({ ...prev, [run.id]: true }));
    try {
      const replayed = await replayWebhookRun(run.id);
      if (matchesCurrentFilter(replayed)) {
        setRuns((prev) => [replayed, ...prev]);
      }

      const prevTimer = feedbackTimers.get(run.id);
      if (prevTimer) clearTimeout(prevTimer);

      setReplayFeedback((prev) => ({
        ...prev,
        [run.id]: replayed.success ? 'sent' : 'failed',
      }));
      const timer = setTimeout(() => {
        setReplayFeedback((prev) => {
          const next = { ...prev };
          delete next[run.id];
          return next;
        });
        feedbackTimers.delete(run.id);
      }, 2500);
      feedbackTimers.set(run.id, timer);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to replay webhook.');
    } finally {
      setReplayingIds((prev) => {
        const next = { ...prev };
        delete next[run.id];
        return next;
      });
    }
  };

  return (
    <section aria-label="Webhook history">
      <PageHeader
        title="History"
        action={
          <button
            type="button"
            class="btn"
            disabled={loading()}
            onClick={() => void fetchPage(true)}
          >
            <RefreshIcon size={15} />
            <span>Refresh</span>
          </button>
        }
      />

      <Show when={error()}>{(msg) => <div class="inline-error server-banner">{msg()}</div>}</Show>
      <Show when={notice()}>
        {(msg) => (
          <div class="history-notice" role="status" aria-live="polite">
            {msg()}
          </div>
        )}
      </Show>

      <Show when={runs().length > 0 || hasActiveFilter()}>
        <div class="history-filters" aria-label="Filter and manage webhook history">
          <label class="visually-hidden" for="history-source-filter">
            Filter by source
          </label>
          <select
            id="history-source-filter"
            class="select history-filter-select"
            value={sourceFilter()}
            onChange={(e) => setSourceFilter(e.currentTarget.value)}
          >
            <option value="">All sources</option>
            <For each={knownSources()}>
              {(id) => <option value={id}>{id}</option>}
            </For>
          </select>

          <label class="visually-hidden" for="history-status-filter">
            Filter by status
          </label>
          <select
            id="history-status-filter"
            class="select history-filter-select"
            value={statusFilter()}
            onChange={(e) => setStatusFilter(e.currentTarget.value as 'all' | 'success' | 'failed')}
          >
            <option value="all">All statuses</option>
            <option value="success">Delivered</option>
            <option value="failed">Failed</option>
          </select>

          <Show when={runs().length > 0}>
            <button
              type="button"
              class="btn btn-danger history-clear-btn"
              disabled={clearing()}
              {...({ popovertarget: clearPanelId } as Record<string, unknown>)}
            >
              <TrashIcon size={14} />
              <span>{clearing() ? 'Clearing…' : 'Clear'}</span>
            </button>

            <div
              ref={clearPanelRef}
              id={clearPanelId}
              class="history-clear-panel"
              aria-label="Clear webhook runs"
              {...({ popover: 'auto' } as Record<string, unknown>)}
              onToggle={(e) => {
                if ((e as ToggleEvent).newState === 'closed') resetClearConfirm();
              }}
            >
              <For each={CLEAR_OPTIONS}>
                {(option) => {
                  const armed = () => armedClearKey() === option.key;
                  return (
                    <>
                      <Show when={option.danger}>
                        <hr class="history-clear-divider" />
                      </Show>
                      <button
                        type="button"
                        class={`history-clear-option${option.danger ? ' is-danger' : ''}${armed() ? ' is-armed' : ''}`}
                        disabled={clearing()}
                        onClick={() => void handleClearChoice(option)}
                      >
                        {armed() ? `Confirm: ${option.label}` : option.label}
                      </button>
                    </>
                  );
                }}
              </For>
            </div>
          </Show>
        </div>
      </Show>

      <Show when={!loading()} fallback={<div class="empty-state">Loading history…</div>}>
        <Show
          when={runs().length > 0}
          fallback={
            <div class="empty-state">
              <p>
                {hasActiveFilter()
                  ? 'No webhook runs match the current filters.'
                  : 'No webhooks sent yet.'}
              </p>
              <Show when={hasActiveFilter()}>
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    setSourceFilter('');
                    setStatusFilter('all');
                  }}
                >
                  Clear filters
                </button>
              </Show>
            </div>
          }
        >
          <div class="item-list history-list">
            <For each={runs()}>
              {(run) => {
                const msgText = () => extractMessageText(run);
                const author = () => extractAuthor(run);
                const media = () => extractMedia(run);
                const isReplaying = () => Boolean(replayingIds()[run.id]);
                const feedback = () => replayFeedback()[run.id];
                const replayLabel = () => {
                  if (isReplaying()) return 'Sending…';
                  if (feedback() === 'sent') return 'Sent';
                  if (feedback() === 'failed') return 'Failed';
                  return 'Replay';
                };

                return (
                  <div class="history-item">
                    <details class="history-details">
                      <summary class="history-summary">
                        <span class="history-summary-main">
                          <span class="history-summary-top">
                            <span class="history-source title-with-icon">
                              <PlatformIcon platform={run.platform} size={14} />
                              <span>{run.source_id}</span>
                            </span>
                            <span class="history-badge history-event-badge">{run.event}</span>
                            <span
                              class={`history-badge history-status-badge${run.success ? ' is-success' : ' is-failed'}`}
                            >
                              {statusLabel(run)}
                            </span>
                            <Show when={run.replay_of}>
                              <span class="history-badge history-replay-badge">Replay</span>
                            </Show>
                          </span>
                          <span class="history-preview">{summarizeRun(run)}</span>
                        </span>
                        <time
                          class="history-time"
                          datetime={run.created_at}
                          title={formatAbsoluteTime(run.created_at)}
                        >
                          {formatRelativeTime(run.created_at)}
                        </time>
                      </summary>

                      <div class="history-body">
                        <Show when={msgText()}>
                          {(text) => (
                            <div class="history-message-block">
                              <Show when={author()}>
                                {(name) => <div class="history-message-author">{name()}</div>}
                              </Show>
                              <p class="history-message-text">{text()}</p>
                            </div>
                          )}
                        </Show>

                        <Show when={media().length > 0}>
                          <div class="history-media-list">
                            <span class="history-meta-label">Media</span>
                            <div class="history-media-links">
                              <For each={media()}>
                                {(item, idx) => {
                                  const href = safeHttpUrl(item);
                                  return (
                                    <Show
                                      when={href}
                                      fallback={<span class="history-meta-value">{item}</span>}
                                    >
                                      {(url) => (
                                        <a
                                          class="inline-link history-media-link"
                                          href={url()}
                                          target="_blank"
                                          rel="noopener noreferrer"
                                        >
                                          Attachment {idx() + 1}
                                        </a>
                                      )}
                                    </Show>
                                  );
                                }}
                              </For>
                            </div>
                          </div>
                        </Show>

                        <dl class="history-meta-grid">
                          <div class="history-meta-item">
                            <dt class="history-meta-label">Destination</dt>
                            <dd class="history-meta-value history-mono">{run.webhook_url}</dd>
                          </div>
                          <div class="history-meta-item">
                            <dt class="history-meta-label">Time</dt>
                            <dd class="history-meta-value">{formatAbsoluteTime(run.created_at)}</dd>
                          </div>
                          <div class="history-meta-item">
                            <dt class="history-meta-label">Attempts</dt>
                            <dd class="history-meta-value">{run.attempts}</dd>
                          </div>
                          <div class="history-meta-item">
                            <dt class="history-meta-label">Delivery ID</dt>
                            <dd class="history-meta-value history-mono">{run.delivery_id}</dd>
                          </div>
                          <Show when={run.replay_of}>
                            {(origId) => (
                              <div class="history-meta-item">
                                <dt class="history-meta-label">Replay of</dt>
                                <dd class="history-meta-value history-mono">{origId()}</dd>
                              </div>
                            )}
                          </Show>
                          <Show when={run.error}>
                            {(errMsg) => (
                              <div class="history-meta-item history-meta-full">
                                <dt class="history-meta-label">Error</dt>
                                <dd class="history-meta-value history-error-text">{errMsg()}</dd>
                              </div>
                            )}
                          </Show>
                        </dl>

                        <details class="history-json-details" open={!msgText()}>
                          <summary class="history-json-summary">Payload JSON</summary>
                          <pre class="history-json-pre">
                            <code>{JSON.stringify(run.payload, null, 2)}</code>
                          </pre>
                        </details>
                      </div>
                    </details>

                    <button
                      type="button"
                      class={`btn history-replay-btn${feedback() === 'sent' ? ' is-sent' : ''}${feedback() === 'failed' ? ' is-failed' : ''}`}
                      disabled={isReplaying()}
                      aria-label={`Replay ${run.event} webhook from ${run.source_id}`}
                      onClick={() => void handleReplay(run)}
                    >
                      <ReplayIcon size={14} />
                      <span>{replayLabel()}</span>
                    </button>
                  </div>
                );
              }}
            </For>
          </div>

          <Show when={hasMore()}>
            <div ref={setSentinelEl} class="history-load-more" aria-live="polite">
              <Show
                when={loadingMore()}
                fallback={
                  <Show when={error() || typeof IntersectionObserver === 'undefined'}>
                    <button type="button" class="btn" onClick={() => void fetchPage(false)}>
                      Load more
                    </button>
                  </Show>
                }
              >
                <span class="field-hint">Loading more…</span>
              </Show>
            </div>
          </Show>
        </Show>
      </Show>
    </section>
  );
}
