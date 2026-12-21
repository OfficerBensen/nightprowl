import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import eyes from "../assets/eyes.png";
import { ChevronIcon } from "./icons";

interface Props {
  onImport: () => void;
  onExport: () => void;
  onKnownHosts: () => void;
  onSnippets: () => void;
  /** Back to the start page: the welcome screen, sessions stay open in their tabs. */
  onHome: () => void;
  onQuickConnect: () => void;
  onSmartCards: () => void;
  onAppearance: () => void;
  onReportIssue: () => void;
  onAbout: () => void;
  /** A newer release to offer beside the icons, or null. */
  updateVersion: string | null;
}

function PaletteIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden="true">
      <path
        d="M8 1.5a6.5 6.5 0 1 0 0 13c.9 0 1.4-.6 1.4-1.3 0-.4-.2-.7-.4-1-.2-.3-.4-.6-.4-1 0-.7.6-1.2 1.3-1.2h1.5a3.1 3.1 0 0 0 3.1-3.1C14.5 3.9 11.6 1.5 8 1.5Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.2"
        strokeLinejoin="round"
      />
      <circle cx="4.6" cy="7.4" r="1" fill="currentColor" />
      <circle cx="6.6" cy="4.6" r="1" fill="currentColor" />
      <circle cx="10" cy="4.6" r="1" fill="currentColor" />
    </svg>
  );
}

function SearchIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="7" cy="7" r="4.8" fill="none" stroke="currentColor" strokeWidth="1.4" />
      <path d="m10.6 10.6 3.6 3.6" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
    </svg>
  );
}

function InfoIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="8" cy="8" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.2" />
      <path d="M8 7.2v4" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
      <circle cx="8" cy="4.9" r=".9" fill="currentColor" />
    </svg>
  );
}

interface Tool {
  key: string;
  label: string;
  title?: string;
  onClick: () => void;
  /** Shown beside the label, in the bar and in the menu. */
  shortcut?: string;
  icon?: ReactNode;
}

/** Gap between tools in the bar; matches `.toolbar-tools { gap }`. */
const GAP = 6;

/** One tool as a bar button. `measure` copies are for sizing only and never take focus. */
function ToolButton({ tool, measure }: { tool: Tool; measure?: boolean }) {
  return (
    <button
      type="button"
      className={`link ${tool.icon || tool.shortcut ? "quick-btn" : ""}`}
      onClick={measure ? undefined : tool.onClick}
      title={tool.title}
      tabIndex={measure ? -1 : undefined}
    >
      {tool.icon}
      {tool.label}
      {tool.shortcut && <kbd>{tool.shortcut}</kbd>}
    </button>
  );
}

/**
 * The tools that do not fit in the bar (at a large text size or a narrow window), as a menu. Arrow keys, Home and End
 * move through it; Escape or Tab closes it; choosing an item closes it and gives focus back to More.
 */
function MoreMenu({ tools }: { tools: Tool[] }) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuId = useId();

  useEffect(() => {
    if (!open) return;
    wrapRef.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
    const away = (e: PointerEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);

  function onMenuKey(e: React.KeyboardEvent<HTMLUListElement>) {
    const items = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="menuitem"]')];
    const at = items.indexOf(document.activeElement as HTMLElement);
    let next: number;
    if (e.key === "ArrowDown") next = (at + 1) % items.length;
    else if (e.key === "ArrowUp") next = (at - 1 + items.length) % items.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = items.length - 1;
    else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      buttonRef.current?.focus();
      return;
    } else if (e.key === "Tab") {
      setOpen(false);
      return;
    } else return;
    e.preventDefault();
    items[next]?.focus();
  }

  return (
    <div className="toolbar-more" ref={wrapRef}>
      <button
        ref={buttonRef}
        type="button"
        className="link quick-btn"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" && !open) {
            e.preventDefault();
            setOpen(true);
          }
        }}
      >
        More
        <ChevronIcon size={0.8} />
      </button>
      {open && (
        <ul className="toolbar-menu" id={menuId} role="menu" aria-label="More tools" onKeyDown={onMenuKey}>
          {tools.map((t) => (
            <li key={t.key} role="none">
              <button
                type="button"
                role="menuitem"
                tabIndex={-1}
                title={t.title}
                onClick={() => {
                  setOpen(false);
                  // Focus back on More first, so a dialog the tool opens returns focus there when it closes.
                  buttonRef.current?.focus();
                  t.onClick();
                }}
              >
                <span>{t.label}</span>
                {t.shortcut && <kbd>{t.shortcut}</kbd>}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * How many tools fit in `available` pixels, in order, leaving room for More when some do not. Widths come from an
 * invisible copy of the whole row, so they follow the text size and the font without any tool being shown twice.
 */
function fitting(widths: number[], moreWidth: number, available: number): number {
  const total = widths.reduce((sum, w, i) => sum + w + (i ? GAP : 0), 0);
  if (total <= available) return widths.length;
  let used = moreWidth;
  let count = 0;
  for (const w of widths) {
    if (used + GAP + w > available) break;
    used += GAP + w;
    count++;
  }
  return count;
}

/** The app bar across the top: logo, tools (the ones that do not fit go under More), and Appearance/About icons. */
export function Toolbar(props: Props) {
  const tools: Tool[] = [
    { key: "home", label: "Home", title: "Back to the start page; open sessions stay in their tabs", onClick: props.onHome },
    {
      key: "quick",
      label: "Quick connect",
      title: "Find a saved connection and open it (Ctrl+K)",
      onClick: props.onQuickConnect,
      shortcut: "Ctrl+K",
      icon: <SearchIcon />,
    },
    { key: "import", label: "Import", onClick: props.onImport },
    { key: "export", label: "Export", onClick: props.onExport },
    { key: "known-hosts", label: "Known hosts", onClick: props.onKnownHosts },
    { key: "snippets", label: "Snippets", onClick: props.onSnippets },
    { key: "smart-cards", label: "Smart cards", onClick: props.onSmartCards },
    { key: "report", label: "Report issue", title: "Report a problem on GitHub, in your browser", onClick: props.onReportIssue },
  ];

  const navRef = useRef<HTMLElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(tools.length);

  useLayoutEffect(() => {
    const nav = navRef.current;
    const measure = measureRef.current;
    if (!nav || !measure) return;
    const update = () => {
      const buttons = [...measure.children] as HTMLElement[];
      const more = buttons.pop();
      const widths = buttons.map((b) => b.getBoundingClientRect().width);
      setShown(fitting(widths, more?.getBoundingClientRect().width ?? 0, nav.clientWidth));
    };
    update();
    // The bar's space changes with the window; the tools' widths change with the text size and font loading.
    const observer = new ResizeObserver(update);
    observer.observe(nav);
    for (const button of measure.children) observer.observe(button);
    return () => observer.disconnect();
  }, []);

  const overflow = tools.slice(shown);

  return (
    <header className="toolbar">
      <button type="button" className="brand" onClick={props.onHome} title="Home">
        <img src={eyes} alt="" />
        <span>Nightprowl</span>
      </button>
      <nav className="toolbar-tools" aria-label="Tools" ref={navRef}>
        {tools.slice(0, shown).map((t) => (
          <ToolButton key={t.key} tool={t} />
        ))}
        {overflow.length > 0 && <MoreMenu tools={overflow} />}
        <div className="toolbar-measure" ref={measureRef} aria-hidden="true">
          {tools.map((t) => (
            <ToolButton key={t.key} tool={t} measure />
          ))}
          <button type="button" className="link quick-btn" tabIndex={-1}>
            More
            <ChevronIcon size={0.8} />
          </button>
        </div>
      </nav>
      <div className="toolbar-icons">
        {props.updateVersion && (
          <button type="button" className="link update-btn" title="See what's new and get it" onClick={props.onAbout}>
            Update to {props.updateVersion}
          </button>
        )}
        <button type="button" className="icon-btn" aria-label="Appearance" title="Appearance" onClick={props.onAppearance}>
          <PaletteIcon />
        </button>
        <button type="button" className="icon-btn" aria-label="About Nightprowl" title="About" onClick={props.onAbout}>
          <InfoIcon />
        </button>
      </div>
    </header>
  );
}
