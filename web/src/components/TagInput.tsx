import { createSignal, createUniqueId, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { CloseIcon } from './Icons';

interface TagInputProps {
  label: string;
  hint?: JSX.Element;
  placeholder?: string;
  values: string[];
  onChange: (next: string[]) => void;
  suggestions?: readonly string[];
}

export function TagInput(props: TagInputProps) {
  const inputId = createUniqueId();
  const hintId = `${inputId}-hint`;
  const [draft, setDraft] = createSignal('');
  let inputRef: HTMLInputElement | undefined;

  const commit = (raw: string) => {
    const parts = raw
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    if (parts.length === 0) return;

    const existing = new Set(props.values);
    const merged = [...props.values];
    for (const part of parts) {
      if (!existing.has(part)) {
        existing.add(part);
        merged.push(part);
      }
    }
    props.onChange(merged);
    setDraft('');
  };

  const removeTag = (value: string) => {
    props.onChange(props.values.filter((item) => item !== value));
  };

  const toggleSuggestion = (item: string) => {
    if (props.values.includes(item)) {
      removeTag(item);
    } else {
      props.onChange([...props.values, item]);
    }
  };

  const handleKeyDown = (e: KeyboardEvent & { currentTarget: HTMLInputElement }) => {
    const current = draft().trim();
    if (e.key === 'Tab' && current.length > 0) {
      e.preventDefault();
      commit(current);
      return;
    }
    if (e.key === 'Enter' || e.key === ',') {
      e.preventDefault();
      commit(current);
      return;
    }
    if (e.key === 'Backspace' && draft().length === 0 && props.values.length > 0) {
      props.onChange(props.values.slice(0, -1));
    }
  };

  return (
    <div class="field">
      <label class="field-label" for={inputId}>
        {props.label}
      </label>
      <Show when={props.hint}>
        <span id={hintId} class="field-hint">
          {props.hint}
        </span>
      </Show>

      <div
        class="tag-input-box"
        onMouseDown={(e) => {
          if (e.target !== e.currentTarget || !inputRef) return;
          e.preventDefault();
          const rect = inputRef.getBoundingClientRect();
          inputRef.focus();
          const pos = e.clientX >= rect.left ? inputRef.value.length : 0;
          inputRef.setSelectionRange(pos, pos);
        }}
      >
        <For each={props.values}>
          {(tag) => (
            <span class="tag-chip">
              <span class="tag-chip-text">{tag}</span>
              <button
                type="button"
                class="tag-remove"
                aria-label={`Remove ${tag}`}
                onClick={() => removeTag(tag)}
              >
                <CloseIcon size={13} />
              </button>
            </span>
          )}
        </For>
        <input
          ref={inputRef}
          id={inputId}
          type="text"
          class="tag-text-input"
          value={draft()}
          placeholder={props.values.length === 0 ? props.placeholder : 'Add another…'}
          aria-describedby={props.hint ? hintId : undefined}
          onInput={(e) => setDraft(e.currentTarget.value)}
          onKeyDown={handleKeyDown}
          onBlur={() => commit(draft())}
        />
      </div>

      <Show when={props.suggestions && props.suggestions.length > 0}>
        <div class="tag-suggestions">
          <For each={props.suggestions}>
            {(item) => {
              const selected = () => props.values.includes(item);
              return (
                <button
                  type="button"
                  class={`tag-suggestion${selected() ? ' selected' : ''}`}
                  aria-pressed={selected() ? 'true' : 'false'}
                  onClick={() => toggleSuggestion(item)}
                >
                  {item}
                </button>
              );
            }}
          </For>
        </div>
      </Show>
    </div>
  );
}
