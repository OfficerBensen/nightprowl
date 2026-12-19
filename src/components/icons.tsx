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
