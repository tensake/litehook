import { createSignal, onCleanup, Show } from 'solid-js';
import { CheckIcon, TrashIcon } from './Icons';

interface ConfirmDeleteButtonProps {
  onConfirm: () => void | Promise<void>;
  label?: string;
  confirmLabel?: string;
  iconOnly?: boolean;
  disabled?: boolean;
  timeoutMs?: number;
}

export function ConfirmDeleteButton(props: ConfirmDeleteButtonProps) {
  const [confirming, setConfirming] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const clearTimer = () => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
  };

  onCleanup(clearTimer);

  const handleClick = async () => {
    if (busy() || props.disabled) return;

    if (!confirming()) {
      setConfirming(true);
      clearTimer();
      timer = setTimeout(() => {
        setConfirming(false);
        timer = undefined;
      }, props.timeoutMs ?? 3000);
      return;
    }

    clearTimer();
    setConfirming(false);
    setBusy(true);
    try {
      await props.onConfirm();
    } finally {
      setBusy(false);
    }
  };

  const baseLabel = () => props.label ?? 'Delete';
  const confirmText = () => props.confirmLabel ?? 'Confirm';

  return (
    <button
      type="button"
      class={`btn btn-danger confirm-delete-btn${props.iconOnly ? ' btn-icon icon-only' : ''}${confirming() ? ' confirming' : ''}`}
      disabled={props.disabled || busy()}
      aria-label={confirming() ? `${confirmText()} ${baseLabel().toLowerCase()}` : baseLabel()}
      title={confirming() ? 'Click again to confirm delete' : baseLabel()}
      onClick={handleClick}
    >
      <Show when={confirming()} fallback={<TrashIcon />}>
        <CheckIcon />
      </Show>
      <Show when={!props.iconOnly}>
        <span>{confirming() ? confirmText() : baseLabel()}</span>
      </Show>
    </button>
  );
}
