import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { ArrowLeftIcon } from './Icons';

interface PageHeaderProps {
  title: string;
  onBack?: () => void;
  backLabel?: string;
  action?: JSX.Element;
}

export function PageHeader(props: PageHeaderProps) {
  return (
    <header class="page-header">
      <div class="page-title-group">
        <Show
          when={props.onBack}
          fallback={<h1 class="page-title">{props.title}</h1>}
        >
          {(onBack) => (
            <button
              type="button"
              class="back-title-btn"
              aria-label={props.backLabel ? `${props.backLabel}: ${props.title}` : `Back: ${props.title}`}
              onClick={() => onBack()()}
            >
              <ArrowLeftIcon size={18} />
              <h1 class="page-title">{props.title}</h1>
            </button>
          )}
        </Show>
      </div>
      <Show when={props.action}>{props.action}</Show>
    </header>
  );
}
