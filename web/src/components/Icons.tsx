import type { JSX } from '@solidjs/web';

interface IconProps {
  size?: number;
}

function Svg(props: { size?: number; children: JSX.Element }) {
  const s = () => props.size ?? 16;
  return (
    <svg
      width={s()}
      height={s()}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
    >
      {props.children}
    </svg>
  );
}

export function ArrowLeftIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="M19 12H5" />
      <path d="m12 19-7-7 7-7" />
    </Svg>
  );
}

export function PlusIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="M12 5v14" />
      <path d="M5 12h14" />
    </Svg>
  );
}

export function TrashIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="M3 6h18" />
      <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" />
      <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6" />
    </Svg>
  );
}

export function CheckIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="M20 6 9 17l-5-5" />
    </Svg>
  );
}

export function CloseIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="M18 6 6 18" />
      <path d="m6 6 12 12" />
    </Svg>
  );
}

export function ChevronRightIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="m9 18 6-6-6-6" />
    </Svg>
  );
}

export function RefreshIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" />
      <path d="M21 3v5h-5" />
      <path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" />
      <path d="M8 16H3v5" />
    </Svg>
  );
}

export function ReplayIcon(props: IconProps) {
  return (
    <Svg size={props.size}>
      <path d="M3 12a9 9 0 1 0 3-6.7L3 8" />
      <path d="M3 3v5h5" />
    </Svg>
  );
}

export function TelegramIcon(props: IconProps) {
  const s = () => props.size ?? 16;
  return (
    <svg
      width={s()}
      height={s()}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      class="platform-icon"
    >
      <path d="M21.94 4.66a1.1 1.1 0 0 0-1.15-.19L2.64 11.46a1.05 1.05 0 0 0 .06 1.98l4.53 1.54 1.75 5.45a.9.9 0 0 0 1.48.38l2.53-2.46 4.78 3.51a1.1 1.1 0 0 0 1.72-.66l2.74-15.42a1.1 1.1 0 0 0-.29-1.12ZM9.9 15.05l-.36 3.22-1.16-3.61 9.54-6.4-8.02 6.79Z" />
    </svg>
  );
}

export function PlatformIcon(props: { platform: string; size?: number }) {
  if (props.platform.startsWith('telegram')) {
    return <TelegramIcon size={props.size} />;
  }
  return null;
}
