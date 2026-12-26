/**
 * Keeps aria-invalid and aria-describedby synchronized with native :user-invalid
 * (with fallback tracking for older browsers without :user-invalid).
 */
export function attachFormValidation(root: HTMLElement): () => void {
  const supportsUserInvalid =
    typeof CSS !== 'undefined' && CSS.supports('selector(:user-invalid)');
  const dirtyState = new WeakMap<HTMLElement, { interacted: boolean; blurred: boolean }>();
  const flagged = new WeakSet<HTMLElement>();

  const linkError = (el: HTMLElement, shown: boolean) => {
    const errorId = el.dataset.error;
    if (!errorId) return;
    const ids = (el.getAttribute('aria-describedby') || '')
      .split(/\s+/)
      .filter((id) => id && id !== errorId);
    if (shown) ids.push(errorId);
    if (ids.length) el.setAttribute('aria-describedby', ids.join(' '));
    else el.removeAttribute('aria-describedby');
  };

  const syncField = (el: EventTarget | null) => {
    if (!(el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement)) {
      return;
    }

    let invalid = false;
    if (supportsUserInvalid) {
      invalid = el.matches(':user-invalid');
    } else {
      const state = dirtyState.get(el);
      invalid = Boolean(state?.interacted && state?.blurred && !el.validity.valid);
      el.classList.toggle('user-invalid-fallback', invalid);
    }

    if (invalid) {
      el.setAttribute('aria-invalid', 'true');
      linkError(el, true);
      flagged.add(el);
    } else if (flagged.has(el) || el.getAttribute('aria-invalid') !== 'true') {
      el.setAttribute('aria-invalid', 'false');
      linkError(el, false);
      flagged.delete(el);
    }
  };

  root
    .querySelectorAll<HTMLElement>('input, select, textarea')
    .forEach((el) => {
      if (!el.hasAttribute('aria-invalid')) el.setAttribute('aria-invalid', 'false');
    });

  const onBlur = (e: Event) => {
    const target = e.target as HTMLElement | null;
    if (target && !supportsUserInvalid) {
      const state = dirtyState.get(target) ?? { interacted: false, blurred: false };
      state.blurred = true;
      dirtyState.set(target, state);
    }
    syncField(target);
  };

  const onInput = (e: Event) => {
    const target = e.target as HTMLElement | null;
    if (target && !supportsUserInvalid) {
      const state = dirtyState.get(target) ?? { interacted: false, blurred: false };
      state.interacted = true;
      dirtyState.set(target, state);
    }
    syncField(target);
  };

  const onInvalid = (e: Event) => {
    const target = e.target as HTMLElement | null;
    if (target && !supportsUserInvalid) {
      dirtyState.set(target, { interacted: true, blurred: true });
    }
    syncField(target);
  };

  root.addEventListener('blur', onBlur, true);
  root.addEventListener('input', onInput);
  root.addEventListener('change', onInput);
  root.addEventListener('invalid', onInvalid, true);

  return () => {
    root.removeEventListener('blur', onBlur, true);
    root.removeEventListener('input', onInput);
    root.removeEventListener('change', onInput);
    root.removeEventListener('invalid', onInvalid, true);
  };
}
