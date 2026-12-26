import { createEffect, createUniqueId, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { CloseIcon } from './Icons';

interface ModalProps {
  open: boolean;
  title: string;
  onClose: () => void;
  dismissible?: boolean;
  headerExtra?: JSX.Element;
  children: JSX.Element;
}

export function Modal(props: ModalProps) {
  const titleId = createUniqueId();
  let dialogRef: HTMLDialogElement | undefined;

  createEffect(
    () => props.open,
    (isOpen) => {
      const dialog = dialogRef;
      if (!dialog) return;
      if (isOpen && !dialog.open) {
        dialog.showModal();
      } else if (!isOpen && dialog.open) {
        dialog.close();
      }
    },
  );

  // Light-dismiss fallback for browsers without native <dialog closedby="any"> support
  createEffect(
    () => [props.open, props.dismissible ?? true] as const,
    ([isOpen, canDismiss]) => {
      const dialog = dialogRef;
      if (!dialog || !isOpen || !canDismiss) return;
      if ('closedBy' in HTMLDialogElement.prototype) return;

      const isOutside = (e: PointerEvent) => {
        const r = dialog.getBoundingClientRect();
        return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
      };

      let pressedOutside = false;
      const onDown = (e: PointerEvent) => {
        pressedOutside = isOutside(e);
      };
      const onUp = (e: PointerEvent) => {
        if (pressedOutside && isOutside(e)) dialog.close();
      };

      dialog.addEventListener('pointerdown', onDown);
      dialog.addEventListener('pointerup', onUp);
      return () => {
        dialog.removeEventListener('pointerdown', onDown);
        dialog.removeEventListener('pointerup', onUp);
      };
    },
  );

  const canDismiss = () => props.dismissible ?? true;

  return (
    <dialog
      ref={dialogRef}
      class="modal"
      aria-labelledby={titleId}
      {...({ closedby: canDismiss() ? 'any' : 'none' } as Record<string, unknown>)}
      onCancel={(e) => {
        if (!canDismiss()) e.preventDefault();
      }}
      onClose={() => {
        if (dialogRef) dialogRef.returnValue = '';
        if (props.open) props.onClose();
      }}
    >
      <div class="modal-header">
        <h1 id={titleId} class="modal-title">
          {props.title}
        </h1>
        <Show when={canDismiss()}>
          <button
            type="button"
            class="btn btn-ghost btn-icon"
            aria-label="Close dialog"
            onClick={() => dialogRef?.close()}
          >
            <CloseIcon size={18} />
          </button>
        </Show>
      </div>
      {props.headerExtra}
      <div class="modal-body">{props.children}</div>
    </dialog>
  );
}
