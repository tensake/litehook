import { createEffect, createSignal, createUniqueId, For, Match, Show, Switch } from 'solid-js';
import {
  cancelAccountAuth,
  startAccountAuth,
  submitAccountCode,
  submitAccountPassword,
} from '../api';
import { ACCOUNT_PLATFORMS, type Account, type AccountPlatform } from '../types';
import { CheckIcon, ChevronRightIcon, PlatformIcon } from './Icons';
import { Modal } from './Modal';

type WizardStep =
  | 'source'
  | 'credentials'
  | 'verifying-credentials'
  | 'code'
  | 'verifying-code'
  | 'password'
  | 'verifying-password'
  | 'done';

const STEP_META: Record<WizardStep, { value: number; label: string }> = {
  source: { value: 1, label: 'Step 1 of 5 · Choose source' },
  credentials: { value: 2, label: 'Step 2 of 5 · Account credentials' },
  'verifying-credentials': { value: 2.5, label: 'Step 2 of 5 · Verifying…' },
  code: { value: 3, label: 'Step 3 of 5 · Verification code' },
  'verifying-code': { value: 3.5, label: 'Step 3 of 5 · Verifying…' },
  password: { value: 4, label: 'Step 4 of 5 · 2FA password' },
  'verifying-password': { value: 4.5, label: 'Step 4 of 5 · Verifying…' },
  done: { value: 5, label: 'Step 5 of 5 · Added' },
};

interface AddAccountModalProps {
  open: boolean;
  onClose: () => void;
  onAdded: (account: Account) => void;
}

export function AddAccountModal(props: AddAccountModalProps) {
  const uid = createUniqueId();
  const [step, setStep] = createSignal<WizardStep>('source');
  const [platform, setPlatform] = createSignal<AccountPlatform>('telegram');
  const [label, setLabel] = createSignal('');
  const [phoneNumber, setPhoneNumber] = createSignal('');
  const [apiId, setApiId] = createSignal('');
  const [apiHash, setApiHash] = createSignal('');
  const [code, setCode] = createSignal('');
  const [password, setPassword] = createSignal('');
  const [sessionId, setSessionId] = createSignal('');
  const [error, setError] = createSignal<string | null>(null);
  const [created, setCreated] = createSignal<Account | null>(null);

  const reset = () => {
    setStep('source');
    setPlatform('telegram');
    setLabel('');
    setPhoneNumber('');
    setApiId('');
    setApiHash('');
    setCode('');
    setPassword('');
    setSessionId('');
    setError(null);
    setCreated(null);
  };

  createEffect(
    () => props.open,
    (isOpen) => {
      if (isOpen) reset();
    },
  );

  const isVerifying = () =>
    step() === 'verifying-credentials' ||
    step() === 'verifying-code' ||
    step() === 'verifying-password';

  const handleClose = () => {
    const activeSession = sessionId();
    if (activeSession && step() !== 'done') {
      void cancelAccountAuth(activeSession);
      setSessionId('');
    }
    props.onClose();
  };

  const applyStepResult = (
    res: { session_id: string; state: 'code' | 'password' | 'ready'; account?: Account },
  ) => {
    setSessionId(res.session_id);
    if (res.state === 'code') {
      setCode('');
      setStep('code');
    } else if (res.state === 'password') {
      setPassword('');
      setStep('password');
    } else {
      setCreated(res.account ?? null);
      setStep('done');
    }
  };

  const handleCredentialsSubmit = async (e: SubmitEvent) => {
    e.preventDefault();
    setError(null);

    const trimmedPhone = phoneNumber().trim();
    const parsedApiId = Number(apiId());
    const trimmedHash = apiHash().trim();

    if (!trimmedPhone) {
      setError('Enter a phone number with country code.');
      return;
    }
    if (!Number.isInteger(parsedApiId) || parsedApiId <= 0) {
      setError('API ID must be a positive number.');
      return;
    }
    if (!trimmedHash) {
      setError('Enter your API hash from my.telegram.org.');
      return;
    }

    setStep('verifying-credentials');
    try {
      const res = await startAccountAuth({
        platform: platform(),
        label: label().trim(),
        phone_number: trimmedPhone,
        api_id: parsedApiId,
        api_hash: trimmedHash,
      });
      applyStepResult(res);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Verification failed.');
      setStep('credentials');
    }
  };

  const handleCodeSubmit = async (e: SubmitEvent) => {
    e.preventDefault();
    setError(null);

    const trimmedCode = code().trim();
    if (!trimmedCode) {
      setError('Enter the verification code sent to Telegram.');
      return;
    }

    setStep('verifying-code');
    try {
      const res = await submitAccountCode(sessionId(), trimmedCode);
      applyStepResult(res);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Invalid verification code.');
      setStep('code');
    }
  };

  const handlePasswordSubmit = async (e: SubmitEvent) => {
    e.preventDefault();
    setError(null);

    if (!password()) {
      setError('Enter your 2FA password.');
      return;
    }

    setStep('verifying-password');
    try {
      const res = await submitAccountPassword(sessionId(), password());
      applyStepResult(res);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Invalid 2FA password.');
      setStep('password');
    }
  };

  const handleDone = () => {
    const account = created();
    if (account) props.onAdded(account);
    props.onClose();
  };

  const meta = () => STEP_META[step()];

  return (
    <Modal
      open={props.open}
      title="Add account"
      dismissible={!isVerifying()}
      onClose={handleClose}
      headerExtra={
        <div class="wizard-progress-wrap">
          <progress
            class="wizard-progress"
            max={5}
            value={meta().value}
            aria-label={meta().label}
          />
          <span class="wizard-step-label">{meta().label}</span>
        </div>
      }
    >
      <Show when={error()}>{(msg) => <div class="inline-error">{msg()}</div>}</Show>

      <Switch>
        <Match when={step() === 'source'}>
          <div class="item-list">
            <For each={ACCOUNT_PLATFORMS}>
              {(item) => (
                <button
                  type="button"
                  class="source-choice"
                  autofocus
                  onClick={() => {
                    setPlatform(item.id);
                    setError(null);
                    setStep('credentials');
                  }}
                >
                  <span class="row-main">
                    <span class="row-title title-with-icon">
                      <PlatformIcon platform={item.id} size={15} />
                      <span>{item.name}</span>
                    </span>
                    <span class="row-sub">{item.description}</span>
                  </span>
                  <ChevronRightIcon />
                </button>
              )}
            </For>
          </div>
        </Match>

        <Match when={step() === 'credentials'}>
          <form class="wizard-form" novalidate onSubmit={handleCredentialsSubmit}>
            <div class="field">
              <label class="field-label" for={`${uid}-label`}>
                Account name
              </label>
              <span id={`${uid}-label-hint`} class="field-hint">
                Optional display label for selecting this account in listeners.
              </span>
              <input
                id={`${uid}-label`}
                class="input"
                type="text"
                placeholder="e.g. Main Telegram"
                aria-describedby={`${uid}-label-hint`}
                value={label()}
                onInput={(e) => setLabel(e.currentTarget.value)}
                autofocus
              />
            </div>

            <div class="field">
              <label class="field-label" for={`${uid}-phone`}>
                Phone number
              </label>
              <span id={`${uid}-phone-hint`} class="field-hint">
                Include country code, e.g. +15551234567.
              </span>
              <input
                id={`${uid}-phone`}
                class="input"
                type="tel"
                autocomplete="tel"
                placeholder="+15551234567"
                aria-describedby={`${uid}-phone-hint`}
                value={phoneNumber()}
                onInput={(e) => setPhoneNumber(e.currentTarget.value)}
              />
            </div>

            <div class="field-group">
              <span class="field-hint">
                Get your API ID and API hash by creating an app at{' '}
                <a
                  class="inline-link"
                  href="https://my.telegram.org/apps"
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  my.telegram.org/apps
                </a>
                .
              </span>
              <div class="field-row">
                <div class="field">
                  <label class="field-label" for={`${uid}-api-id`}>
                    API ID
                  </label>
                  <input
                    id={`${uid}-api-id`}
                    class="input"
                    type="number"
                    min={1}
                    placeholder="1234567"
                    value={apiId()}
                    onInput={(e) => setApiId(e.currentTarget.value)}
                  />
                </div>

                <div class="field">
                  <label class="field-label" for={`${uid}-api-hash`}>
                    API Hash
                  </label>
                  <input
                    id={`${uid}-api-hash`}
                    class="input"
                    type="password"
                    autocomplete="off"
                    placeholder="32-char hash"
                    value={apiHash()}
                    onInput={(e) => setApiHash(e.currentTarget.value)}
                  />
                </div>
              </div>
            </div>

            <div class="wizard-actions">
              <button
                type="button"
                class="btn btn-ghost"
                onClick={() => {
                  setError(null);
                  setStep('source');
                }}
              >
                Back
              </button>
              <button type="submit" class="btn btn-primary">
                Continue
              </button>
            </div>
          </form>
        </Match>

        <Match when={isVerifying()}>
          <div class="wizard-status" role="status" aria-live="polite">
            <p class="wizard-status-title">Verifying…</p>
            <p class="wizard-status-sub">Connecting to Telegram.</p>
          </div>
        </Match>

        <Match when={step() === 'code'}>
          <form class="wizard-form" novalidate onSubmit={handleCodeSubmit}>
            <div class="field">
              <label class="field-label" for={`${uid}-code`}>
                Verification code
              </label>
              <span id={`${uid}-code-hint`} class="field-hint">
                Enter the login code sent to {phoneNumber()}.
              </span>
              <input
                id={`${uid}-code`}
                class="input"
                type="text"
                inputmode="numeric"
                autocomplete="one-time-code"
                placeholder="12345"
                aria-describedby={`${uid}-code-hint`}
                value={code()}
                onInput={(e) => setCode(e.currentTarget.value)}
                autofocus
              />
            </div>

            <div class="wizard-actions">
              <button
                type="button"
                class="btn btn-ghost"
                onClick={() => {
                  const active = sessionId();
                  if (active) {
                    void cancelAccountAuth(active);
                    setSessionId('');
                  }
                  setError(null);
                  setStep('credentials');
                }}
              >
                Back
              </button>
              <button type="submit" class="btn btn-primary">
                Verify code
              </button>
            </div>
          </form>
        </Match>

        <Match when={step() === 'password'}>
          <form class="wizard-form" novalidate onSubmit={handlePasswordSubmit}>
            <div class="field">
              <label class="field-label" for={`${uid}-password`}>
                2FA password
              </label>
              <span id={`${uid}-password-hint`} class="field-hint">
                Enter your Telegram two-step verification password.
              </span>
              <input
                id={`${uid}-password`}
                class="input"
                type="password"
                autocomplete="current-password"
                placeholder="Cloud password"
                aria-describedby={`${uid}-password-hint`}
                value={password()}
                onInput={(e) => setPassword(e.currentTarget.value)}
                autofocus
              />
            </div>

            <div class="wizard-actions">
              <div class="wizard-actions-end">
                <button type="submit" class="btn btn-primary">
                  Verify password
                </button>
              </div>
            </div>
          </form>
        </Match>

        <Match when={step() === 'done'}>
          <div class="wizard-form">
            <div class="wizard-status" role="status" aria-live="polite">
              <CheckIcon size={28} />
              <p class="wizard-status-title">Added!</p>
              <p class="wizard-status-sub">
                {created()?.label ?? 'Account'} is saved and ready to use in any listener.
              </p>
            </div>
            <div class="wizard-actions">
              <div class="wizard-actions-end">
                <button type="button" class="btn btn-primary" autofocus onClick={handleDone}>
                  Done
                </button>
              </div>
            </div>
          </div>
        </Match>
      </Switch>
    </Modal>
  );
}
