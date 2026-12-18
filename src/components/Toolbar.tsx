import eyes from "../assets/eyes.png";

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
  onAbout: () => void;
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

/** The app bar across the top: logo, tools, and Appearance/About as icons on the right. */
export function Toolbar(props: Props) {
  return (
    <header className="toolbar">
      <button type="button" className="brand" onClick={props.onHome} title="Home">
        <img src={eyes} alt="" />
        <span>Nightprowl</span>
      </button>
      <nav className="toolbar-tools" aria-label="Tools">
        <button type="button" className="link" onClick={props.onHome} title="Back to the start page; open sessions stay in their tabs">
          Home
        </button>
        <button type="button" className="link quick-btn" onClick={props.onQuickConnect} title="Find a saved connection and open it (Ctrl+K)">
          <SearchIcon />
          Quick connect
          <kbd>Ctrl+K</kbd>
        </button>
        <button type="button" className="link" onClick={props.onImport}>
          Import
        </button>
        <button type="button" className="link" onClick={props.onExport}>
          Export
        </button>
        <button type="button" className="link" onClick={props.onKnownHosts}>
          Known hosts
        </button>
        <button type="button" className="link" onClick={props.onSnippets}>
          Snippets
        </button>
        <button type="button" className="link" onClick={props.onSmartCards}>
          Smart cards
        </button>
      </nav>
      <div className="spacer" />
      <div className="toolbar-icons">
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
