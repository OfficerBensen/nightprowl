/**
 * Small line icons for buttons, drawn on a 16-unit grid with a 1.4 stroke and round ends, to match the app bar's and
 * sidebar's icons. Sized in em so they follow the window text size. Always decorative: the button they sit in carries
 * the name (aria-label or visible text).
 */

interface IconProps {
  /** Size in em of the surrounding text; 1.15em is about 15px at the default 13px. */
  size?: number;
}

function Icon({ size = 1.15, children }: IconProps & { children: React.ReactNode }) {
  return (
    <svg
      className="icon"
      width={`${size}em`}
      height={`${size}em`}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {children}
    </svg>
  );
}

export function CloseIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="m4.5 4.5 7 7m0-7-7 7" />
    </Icon>
  );
}

export function PlusIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M8 3.5v9M3.5 8h9" />
    </Icon>
  );
}

export function MinusIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M3.5 8h9" />
    </Icon>
  );
}

/** Connect: a filled play triangle, so it reads at a glance in a dense list. */
export function PlayIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M5.5 3.8v8.4L12 8Z" fill="currentColor" />
    </Icon>
  );
}

export function ArrowUpIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M8 13V3.5M4 7.5l4-4 4 4" />
    </Icon>
  );
}

export function HomeIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M2.5 7.5 8 3l5.5 4.5M4 6.5v6.5h3v-3.5h2V13h3V6.5" />
    </Icon>
  );
}

export function SearchIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <circle cx="7" cy="7" r="4.8" />
      <path d="m10.6 10.6 3.6 3.6" />
    </Icon>
  );
}

/** Import: an arrow going down into a tray. */
export function ImportIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M8 2v7.5M5 6.7l3 3 3-3M2.5 10.5v3h11v-3" />
    </Icon>
  );
}

/** Export: an arrow going up out of a tray. */
export function ExportIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M8 9.7V2M5 5l3-3 3 3M2.5 10.5v3h11v-3" />
    </Icon>
  );
}

export function SettingsIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <circle cx="8" cy="8" r="2" />
      <path d="M6.8 1.8h2.4l.4 1.8 1.3.8 1.8-.6 1.2 2.1-1.4 1.2v1.8l1.4 1.2-1.2 2.1-1.8-.6-1.3.8-.4 1.8H6.8l-.4-1.8-1.3-.8-1.8.6-1.2-2.1 1.4-1.2V7.1L2.1 5.9l1.2-2.1 1.8.6 1.3-.8Z" />
    </Icon>
  );
}

/** Known hosts: a server whose identity has been checked. */
export function KnownHostsIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M13.5 7V3.5a1 1 0 0 0-1-1h-9a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h3M2.5 8h6M5 5.2h.01M5 10.8h.01M9 11.6l1.9 1.9 3.6-3.8" />
    </Icon>
  );
}

/** Smart card: a card with its contact chip. */
export function SmartCardIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <rect x="1.5" y="3" width="13" height="10" rx="1.5" />
      <path d="M4 6h3.5v3.5H4ZM4 7.75h3.5M10 10.5h2" />
    </Icon>
  );
}

export function RefreshIcon(props: IconProps) {
  return (
    <Icon {...props}>
      <path d="M12.8 8a4.8 4.8 0 1 1-1.4-3.4M12.5 2.5v3h-3" />
    </Icon>
  );
}

export function ChevronIcon({ direction = "down", ...props }: IconProps & { direction?: "down" | "up" | "right" }) {
  const d = { down: "m4 6 4 4 4-4", up: "m4 10 4-4 4 4", right: "m6 4 4 4-4 4" }[direction];
  return (
    <Icon {...props}>
      <path d={d} />
    </Icon>
  );
}
